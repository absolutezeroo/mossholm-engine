//! The edit systems of a frame, in stage `Intents` after the intent reader: the requests whose
//! tick has come applied ([`apply_edit_requests`]), their consequences settled and journaled
//! ([`settle_edits`]), then sent ([`send_edit_results`]). They pass one
//! [`FrameEdits`] along; the rules themselves are [`check_and_apply`](super::check_and_apply)'s.
//!
//! A server that is late simulates several ticks in one frame: the requests are then applied
//! after each of them ([`another_tick_follows`]), or the one a player made at the first would
//! come after the last (ADR 0070). What follows from them is still settled once a frame.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::blocks::Way;
use game_net::{Act, PlayerAction, WorldChannel};
use game_profiler::Measure;
use game_protocol::{Edit, PlayerId, SoundName, WorldToClient};
use game_sim::{
    Applied, Blocks, Bodies, BodyState, HandsChange, Items, PlayModes, PlayerMode, Recipes, SimPos,
    Statuses, Tick, VoxelWorld, body_in, breaks_at_once, exchanged, hands_of,
};
use game_voxel::{Aabb, BlockId, BlockPos};
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, ControlledBy, MessageSender};

use super::check::{broken, worked};
use super::gone::Breaker;
use super::stock::{Purse, Spent};
use super::{
    Counts, Deed, EditContext, EditDecisionSink, EditHolds, EditJudge, EditLimiter, Editor,
    FlowContext, FrameEdits, Held, HeldEdit, HeldEdits, HeldRequest, Requester, edit_rights,
};
use crate::commands::{Rights, ServerRights};
use crate::creatures::{Creatures, Kinds};
use crate::effects::{ParticlesAsked, SoundsAsked};
use crate::far::ServerSurface;
use crate::gauges::Dead;
use crate::lying::Lying;
use crate::mechanisms::trace::MechanismTrace;
use crate::mechanisms::{BlockUpdates, BodiesStruck, Bounded, CollapseRules, MechanismLimits};
use crate::protected::Areas;
use crate::schedule::ServerSet;
use crate::session::{HostLink, LinkIdentity, SessionPlayer, Sessions};
use crate::streaming::{ChunkHolders, ChunkStream};
use crate::world::{
    BlockData, BlockDataLimits, BlockFluids, BlockWork, ChunkSaves, LoadedChunks, ServerSky,
    StaleChunks, WorldClock, WorldLimits,
};

/// Parts of [`settle_edits`] for the profiler: the fluids whose turn has come, what the frame's
/// changes make fall and move, the turns they give the fluids around them, whoever else they are
/// told to, and what is kept of them.
static FLOW: Measure = Measure::new("edits.flow");
static SETTLE: Measure = Measure::new("edits.settle");
static WAKE: Measure = Measure::new("edits.wake");
static TELL: Measure = Measure::new("edits.tell");
static KEEP: Measure = Measure::new("edits.keep");
/// Parts of what is kept: the far view's surface, what blocks held that went, and the journal.
static KEEP_SURFACE: Measure = Measure::new("edits.keep.surface");
static KEEP_BLOCKS: Measure = Measure::new("edits.keep.blocks");
static KEEP_JOURNAL: Measure = Measure::new("edits.keep.journal");

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<FrameEdits>()
        .init_resource::<EditJudge>()
        .init_resource::<EditHolds>()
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
    app.add_systems(
        Update,
        // Every block of the frame changed, and the frame not emptied yet.
        wake_creatures
            .in_set(ServerSet::Intents)
            .after(settle_edits)
            .before(send_edit_results)
            .run_if(resource_exists::<Creatures>)
            .run_if(crate::shutdown::running),
    );
    app.add_systems(
        FixedLast,
        apply_edit_requests
            .run_if(crate::shutdown::running)
            .run_if(another_tick_follows),
    );
}

/// The creatures beside a cell the frame changed are moved again, and those around hear who was at work.
pub(crate) fn wake_creatures(frame: Res<'_, FrameEdits>, mut creatures: ResMut<'_, Creatures>) {
    let creatures = creatures.bypass_change_detection();
    creatures.wake_around(frame.changed_cells());
    for &player in frame.at_work() {
        creatures.hear_work(player);
    }
}

/// Whether this frame simulates one more tick after the one just simulated: the last one's
/// requests are applied in `Update`, once this frame's messages are read.
fn another_tick_follows(time: Res<'_, Time<Fixed>>) -> bool {
    time.overstep() >= time.timestep()
}

/// A player that may ask for an edit: where it is, its body, the link that plays it, who it is, its mode,
/// whether it is dead, and its statuses.
type Asking = (
    &'static SimPos,
    Option<&'static BodyState>,
    Option<&'static ControlledBy>,
    Option<&'static SessionPlayer>,
    Option<&'static PlayerMode>,
    Has<Dead>,
    Option<&'static Statuses>,
);

/// Who asks for the edits, and what each may do.
#[derive(SystemParam)]
pub(crate) struct Editors<'w, 's> {
    players: Query<'w, 's, Asking>,
    bodies: Res<'w, Bodies>,
    modes: PlayModes<'w>,
    sessions: Res<'w, Sessions>,
    server: Option<Res<'w, ServerRights>>,
    creatures: Option<Res<'w, Creatures>>,
    kinds: Option<Res<'w, Kinds>>,
}

impl Editors<'_, '_> {
    /// The player of `link`, known by `identity`, and its entity, with what the link's `rights` and its
    /// mode allow it; `None` for a dead one, which edits nothing.
    fn of(
        &self,
        link: Entity,
        identity: Option<&LinkIdentity>,
        rights: Option<&Rights>,
        now: Tick,
    ) -> Option<(Entity, Editor)> {
        let player = self.sessions.player_of_link(link, identity, |entity| {
            let (_, _, owner, ..) = self.players.get(entity).ok()?;
            owner.map(|owner| owner.owner)
        })?;
        let (pos, body, _, session, mode, dead, statuses) = self.players.get(player).ok()?;
        if dead {
            return None;
        }
        let rules = self.modes.rules(mode);
        let (may_build, may_interact) = edit_rights(self.server.as_deref(), rights, rules);
        let hands = hands_of(statuses, now);
        let editor = Editor {
            feet: pos.0,
            body: hands.on(body_in(rules, self.bodies.of(body))),
            player: session?.player,
            may_build,
            may_interact,
            breaks_at_once: false,
            hand: None,
            hands,
        };
        Some((player, editor))
    }

    /// Every player's box, but the dead ones', which nobody sees: no block is placed in one.
    fn bodies(&self) -> Vec<Aabb> {
        let boxes = self.players.iter().filter(|(.., dead, _)| !dead);
        boxes
            .map(|(at, body, ..)| self.bodies.of(body).aabb(at.0))
            .collect()
    }

    /// The boxes of the creatures around `at`, in which no block is placed either.
    fn creatures_near(&self, at: BlockPos) -> impl Iterator<Item = Aabb> + '_ {
        (self.creatures.as_deref().zip(self.kinds.as_deref()))
            .into_iter()
            .flat_map(move |(creatures, kinds)| creatures.boxes_near(at, kinds, &self.bodies))
    }
}

/// Applies the edit requests whose tick has come ([`HeldEdits`]), link by link in arrival order,
/// through the edit rules (refusing everything while the world cannot be saved), each accepted
/// break followed by the collapse it may bring (ADR 0045). This runs after the tick is simulated,
/// so the players stand where the client that asked saw its own at that tick. The editor is the
/// link's own player ([`Sessions::player_of_link`]), never a message field; what it may do comes
/// from the link's rights (ADR 0041; unknown rights allow nothing).
///
/// What a player mines, and each block it breaks, places or uses, is put on it for the others to see
/// ([`PlayerAction`], ADR 0074).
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
    editors: Editors<'_, '_>,
    mut actions: Query<'_, '_, &mut PlayerAction>,
    items: Option<Res<'_, Items>>,
    chunks: LoadedChunks<'_>,
    blocks: Res<'_, Blocks>,
    tick: Res<'_, Tick>,
    world_limits: Res<'_, WorldLimits>,
    limits: Res<'_, MechanismLimits>,
    mut saves: ResMut<'_, ChunkSaves>,
    mut collapse_rules: Option<ResMut<'_, CollapseRules>>,
    decision_sink: Option<Res<'_, EditDecisionSink>>,
    updates: Res<'_, BlockUpdates>,
    mut purse: Purse<'_, '_>,
    // Who may keep an edit from being made, and who watches: one parameter, a system taking so many.
    // Then the data a block placed out of a hand brings, and what it is held to; last, what items make of blocks.
    (areas, mut judge, mut holds, trace, mut block_data, data_limits, recipes): (
        Option<Res<'_, Areas>>,
        ResMut<'_, EditJudge>,
        ResMut<'_, EditHolds>,
        Res<'_, MechanismTrace>,
        Option<ResMut<'_, BlockData>>,
        Option<Res<'_, BlockDataLimits>>,
        Option<Res<'_, Recipes>>,
    ),
) {
    let LoadedChunks {
        mut world,
        mut messages,
        mut residency,
    } = chunks;
    let limits = limits.clamped();
    // The decisions when a binary asked for them (the `game` binary's
    // inspector).
    frame.open(!saves.accepts_edits(), decision_sink.is_some());
    frame.follow_trace(&trace);
    // Every player's box, built at the frame's first edit request only, how many they are, and after
    // them those of the creatures around the edit under way.
    let mut bodies: Option<(Vec<Aabb>, usize)> = None;
    for (link, mut limiter, mut held, rights, host, identity) in &mut links {
        let mut asking = None;
        // Tick by tick: what is in its hand, and what that changes, counts while it is so.
        if let Some(tool) = limiter.mines_with() {
            let by = *asking.get_or_insert_with(|| editors.of(link, identity, rights, *tick));
            let (player, editor) = by.unzip();
            let hands = editor.map_or_else(HandsChange::default, |editor| editor.hands);
            let in_hand = tool.is_none_or(|tool| purse.in_hand(player, tool));
            limiter.go_on_mining(hands, in_hand, *tick);
        }
        while let Some(HeldEdit {
            tick: asked_at,
            request,
        }) = held.take_due(*tick)
        {
            // The same for every request of the link: looked up at its first one.
            let asking = *asking.get_or_insert_with(|| editors.of(link, identity, rights, *tick));
            let (player, mut editor) = asking.unzip();
            let mut action = player.and_then(|player| actions.get_mut(player).ok());
            let mut show = |act: Act, broke: bool| {
                if let Some(action) = action.as_mut() {
                    let broken = action.broken.wrapping_add(u8::from(broke));
                    let now = **action;
                    action.set_if_neq(PlayerAction { act, broken, ..now });
                }
            };
            let (seq, edit) = match request {
                HeldRequest::Edit { seq, edit } => (seq, edit),
                HeldRequest::StopMining => {
                    limiter.stop_mining();
                    show(Act::Nothing, false);
                    continue;
                }
                HeldRequest::Mine { block, item } => {
                    // What it says it holds, if it has one.
                    let held = item
                        .filter(|&item| purse.has_tool(player, item))
                        .zip(items.as_deref())
                        .and_then(|(item, items)| Some((item, items.get(item)?.tool.clone()?)));
                    let in_hand =
                        (held.as_ref()).is_none_or(|&(tool, _)| purse.in_hand(player, tool));
                    limiter.start_mining(&world, editor, block, (held, in_hand), *tick);
                    // What a container holds is read while it is mined.
                    if editor.is_some()
                        && let Some(cell) = world.cell(block)
                    {
                        holds.want(cell.first, block);
                    }
                    show(limiter.act(&blocks), false);
                    continue;
                }
            };
            let (bodies, players) = bodies.get_or_insert_with(|| {
                let players = editors.bodies();
                let count = players.len();
                (players, count)
            });
            bodies.truncate(*players);
            bodies.extend(editors.creatures_near(edit.targeted()));
            let breaks = matches!(edit, Edit::Break { .. } | Edit::BreakPart { .. });
            if breaks && let (Some(player), Some(editor)) = (player, &mut editor) {
                let held = purse.held(player).zip(items.as_deref());
                let held = held.and_then(|(kind, items)| items.get(kind));
                editor.breaks_at_once = breaks_at_once(purse.rules(player), held);
            }
            // Asked at each press: the one before may have used it up.
            if let (Some(editor), Edit::Interact { .. } | Edit::Scoop { .. } | Edit::Pour { .. }) =
                (&mut editor, edit)
            {
                let early = limiter.mining_tolerance;
                editor.hand = purse.hand(
                    player,
                    items.as_deref().map(|items| &items.0),
                    (*tick, early),
                );
            }
            let mut ctx = EditContext {
                world: &mut world,
                registry: &blocks,
                players: bodies,
                residency: &mut residency,
                caps: world_limits.modified_caps(),
                now: *tick,
                scheduled: Some((&updates.scheduled, limits.schedule.max_per_chunk)),
                timed: Some(&updates.timed),
                worked: recipes.as_deref().map(|recipes| recipes.0.worked()),
            };
            // Before the break: granted, it ends the mining that says what worked.
            let at_work = broken(&ctx, edit).and_then(|(cell, block)| {
                let tool = limiter.tool_at_work(&blocks, edit.targeted(), cell, block);
                // Its last use may have gone to something else since.
                tool.filter(|&tool| purse.has_tool(player, tool))
            });
            // Before the press too: granted, the block is another.
            let work = worked(&ctx, edit, editor).map(|(work, _)| work);
            let places = match edit {
                Edit::Place { block, .. } => Some(block),
                _ => None,
            };
            // What the item in hand becomes by a fluid it takes or pours.
            let hand = editor.and_then(|editor| editor.hand);
            let exchange = (ctx.worked.zip(hand)).and_then(|hand| exchanged(&blocks, edit, hand));
            let from = Requester {
                link,
                host,
                editor,
                asked_at,
                stocked: places.is_none_or(|block| {
                    purse.holds(player, block)
                        && purse.carried_len(player, block).is_none_or(|bytes| {
                            let room = block_data.as_deref().zip(data_limits.as_deref());
                            room.is_some_and(|room| data_fits(room, edit, bytes))
                        })
                }) && exchange.is_none_or(|(becomes, _)| purse.has_room(player, becomes)),
                areas: areas.as_deref(),
                judge: judge.0.as_deref_mut(),
                holds: Some(&mut holds),
                limiter: &mut limiter,
            };
            let first = frame.records.len();
            let applied = frame.request(&mut ctx, &mut messages, from, seq, edit);
            if let Some(applied) = &applied {
                frame.note_edit(&blocks, edit, applied, first);
            }
            if let (Some(applied), Some(editor)) = (&applied, editor) {
                // Of the chunk as the whole edit left it: there is one, or it was refused.
                let revision = messages.revision(applied.pos.chunk()).unwrap_or_default();
                frame.did(Deed::of(edit, editor.player, applied, revision));
            }
            // A container placed is read; a block used that opens a screen is for who opens it.
            if let Some(applied) = &applied {
                match edit {
                    Edit::Place { block, .. } => holds.want(block, applied.pos),
                    // One that was worked was not opened.
                    Edit::Interact { .. } if work.is_some() => {}
                    Edit::Interact { .. } => {
                        let block = ctx.world.cell(applied.pos).map(|cell| cell.first);
                        if block.is_some_and(|block| holds.opens(block))
                            && let Some(player) = player
                        {
                            holds.used.push((player, applied.pos));
                        }
                    }
                    Edit::Break { .. }
                    | Edit::BreakPart { .. }
                    | Edit::Scoop { .. }
                    | Edit::Pour { .. } => {}
                }
            }
            // Granted or not, a break is the end of a mining: refused, its client starts again.
            if breaks {
                show(Act::Nothing, applied.is_some());
                let by = player.map(|player| Breaker {
                    player,
                    tool: at_work,
                    at_once: editor.is_some_and(|editor| editor.breaks_at_once),
                });
                for change in applied.iter().flat_map(Applied::cells) {
                    let cells = [change.old, change.new];
                    frame.went(&blocks, change.pos, cells, Way::Broken, by);
                }
                // The tool that did the work is worn by it, once its blocks are journaled.
                if applied.is_some()
                    && let Some((player, kind)) = player.zip(at_work)
                    && !purse.rules(player).free_items
                {
                    frame.used_tool(player, kind);
                    purse.mined(player, kind, items.as_deref().map(|items| &items.0));
                }
            } else if applied.is_some() {
                if let Some(action) = action.as_mut() {
                    action.used = action.used.wrapping_add(1);
                }
                if let Some(work) = work
                    && let Some(applied) = &applied
                    && let Some(items) = items.as_deref()
                    && let Some(by) = player.zip(editor.and_then(|editor| editor.hand))
                {
                    let block = (applied.pos, applied.old.first);
                    // What comes out of it waits for that to be paid (`take_placed`).
                    let cost = purse.work(by, work, block, items, (*tick, &mut *saves));
                    if let Some(cost) = cost {
                        frame.worked_block(cost);
                    }
                }
                if let Some((becomes, sound)) = exchange
                    && let Some(applied) = &applied
                {
                    for change in applied.cells() {
                        let cells = [change.old, change.new];
                        frame.went(&blocks, change.pos, cells, Way::Washed, None);
                    }
                    if let Some(sound) = sound.and_then(SoundName::new) {
                        frame.heard_at(sound, applied.pos);
                    }
                    let (taken, poured) = (applied.old_fluid, applied.new_fluid);
                    let fluid = if poured == BlockId::AIR {
                        taken
                    } else {
                        poured
                    };
                    let cost = player.zip(items.as_deref()).and_then(|(player, items)| {
                        purse.exchange(player, becomes, (applied.pos, fluid), items)
                    });
                    if let Some(cost) = cost {
                        frame.worked_block(cost);
                    }
                }
                if let Some((player, block)) = player.zip(places) {
                    match purse.spend(player, block) {
                        Spent::Free => {}
                        Spent::Plain => frame.placed_block(player, block, false),
                        Spent::Held(data) => {
                            frame.placed_block(player, block, true);
                            let put = applied.as_ref().zip(block_data.as_deref_mut());
                            if let Some((applied, table)) = put
                                && let Some(kind) = blocks.block_type(block)
                            {
                                // What came before is followed first: the cell may have lost a
                                // block this frame.
                                frame.follow_block_data(table, &blocks, &mut saves);
                                table.set(applied.pos, kind, Some(data), &mut saves);
                            }
                        }
                    }
                }
            }
            // A break may bring a structure down with it (ADR 0045).
            if let (Some(applied), Some(rules)) = (applied, collapse_rules.as_deref_mut()) {
                frame.collapse_from(
                    &mut ctx,
                    &mut messages,
                    rules,
                    &applied,
                    editor,
                    limits.collapse_max_cells,
                );
            }
        }
    }
}

/// Whether the blocks of the chunks a placement of `edit` may land in have room for `bytes`
/// more of data.
fn data_fits((data, limits): (&BlockData, &BlockDataLimits), edit: Edit, bytes: usize) -> bool {
    let Edit::Place { against, face, .. } = edit else {
        return false;
    };
    bytes <= limits.block_bytes
        && [against, face.neighbor(against)].into_iter().all(|pos| {
            let chunk = pos.chunk();
            data.chunk_bytes(chunk).saturating_add(bytes) <= limits.chunk_bytes
        })
}

/// A player in the world: where it is, who it is, the link that plays it, its mode, and whether it is
/// dead.
type Standing = (
    &'static SimPos,
    Option<&'static BodyState>,
    &'static SessionPlayer,
    Option<&'static ControlledBy>,
    Option<&'static PlayerMode>,
    Has<Dead>,
);

/// The players in the world, and what each may do there.
#[derive(SystemParam)]
pub(crate) struct Standings<'w, 's> {
    players: Query<'w, 's, Standing>,
    bodies: Res<'w, Bodies>,
    modes: PlayModes<'w>,
    rights: Query<'w, 's, &'static Rights>,
    server: Option<Res<'w, ServerRights>>,
}

impl Standings<'_, '_> {
    /// Every player's box, but the dead ones', which nobody sees.
    fn bodies(&self) -> Vec<Aabb> {
        let boxes = self.players.iter().filter(|(.., dead)| !dead);
        boxes
            .map(|(at, body, ..)| self.bodies.of(body).aabb(at.0))
            .collect()
    }

    /// The players blocks feel (ADR 0058), each with its box: those who may interact, as for a
    /// press (ADR 0041). A step is an interaction made with the feet: whoever may press nothing
    /// would else open with a plate what they may not open by hand. No link, unknown rights, or dead:
    /// not felt.
    fn felt(&self) -> Vec<(PlayerId, Aabb)> {
        let may_interact = |link: Option<&ControlledBy>, mode: Option<&PlayerMode>| {
            let rights = link.and_then(|link| self.rights.get(link.owner).ok());
            edit_rights(self.server.as_deref(), rights, self.modes.rules(mode)).1
        };
        self.players
            .iter()
            .filter(|(.., link, mode, dead)| !dead && may_interact(*link, *mode))
            .map(|(at, body, session, ..)| (session.player, self.bodies.of(body).aabb(at.0)))
            .collect()
    }
}

/// What follows the world's changes: the chunks whose bytes are to be made again, the open sky, the
/// far view's surface, and the saves.
#[derive(SystemParam)]
pub(crate) struct Followers<'w> {
    stale: ResMut<'w, StaleChunks>,
    sky: ResMut<'w, ServerSky>,
    surface: Option<ResMut<'w, ServerSurface>>,
    saves: ResMut<'w, ChunkSaves>,
    data: Option<ResMut<'w, BlockData>>,
    work: Option<ResMut<'w, BlockWork>>,
    fluids: Option<ResMut<'w, BlockFluids>>,
    holds: Option<ResMut<'w, EditHolds>>,
    particles: ResMut<'w, ParticlesAsked>,
    sounds: ResMut<'w, SoundsAsked>,
    struck: ResMut<'w, BodiesStruck>,
}

/// What lies in the world, for the blocks that count it, and what each item is; and the areas mods protect,
/// for the blocks that move a fluid by themselves.
#[derive(SystemParam)]
pub(crate) struct LiesAround<'w> {
    lying: Option<ResMut<'w, Lying>>,
    items: Option<Res<'w, Items>>,
    areas: Option<Res<'w, Areas>>,
}

/// Every frame, edits or not: what time does, the changes' consequences (blocks losing their support
/// or coming down, the queued cascade and the support catch-up, within the tick's budgets), each
/// changed chunk marked stale (its bytes are made when read), the open sky and the far view's surface
/// brought up to date, then the frame journaled before anything is sent (committed with this tick,
/// `commit_chunk_saves`).
pub(crate) fn settle_edits(
    mut frame: ResMut<'_, FrameEdits>,
    chunks: LoadedChunks<'_>,
    blocks: Res<'_, Blocks>,
    mut updates: ResMut<'_, BlockUpdates>,
    world_limits: Res<'_, WorldLimits>,
    limits: Res<'_, MechanismLimits>,
    followers: Followers<'_>,
    tick: Res<'_, Tick>,
    holders: Res<'_, ChunkHolders>,
    standings: Standings<'_, '_>,
    clock: Res<'_, WorldClock>,
    mut trace: ResMut<'_, MechanismTrace>,
    mut around: LiesAround<'_>,
) {
    let LoadedChunks {
        mut world,
        mut messages,
        mut residency,
    } = chunks;
    let Followers {
        mut stale,
        mut sky,
        mut surface,
        mut saves,
        mut data,
        mut work,
        mut fluids,
        mut holds,
        mut particles,
        mut sounds,
        mut struck,
    } = followers;
    let limits = limits.clamped();
    frame.begin_settling();
    frame.follow_trace(&trace);
    frame.note_rest(&blocks);
    // The changes blocks were owed by now (ADR 0052), those time makes (ADR 0053), the cells covers take
    // (ADR 0060), what blocks answer to what happened to them (ADR 0058), then the fluids whose turn has come (ADR 0047), before the
    // blocks settle: what they make is a change of this frame.
    let updates = &mut *updates;
    let clock = clock.ticks();
    frame.arrive(&world, &blocks, updates);
    let (bodies, felt) = (standings.bodies(), standings.felt());
    let mut flow = FlowContext {
        world: &mut world,
        registry: &blocks,
        residency: &mut residency,
        caps: world_limits.modified_caps(),
        messages: &mut messages,
        now: tick.0,
    };
    let observed = |chunk| holders.is_held(chunk);
    for asked in
        (holds.as_deref_mut()).map_or_else(Vec::new, |holds| std::mem::take(&mut holds.turned))
    {
        frame.turn_block(&mut flow, &bodies, asked);
    }
    frame.fire(
        &mut flow,
        &mut updates.scheduled,
        limits.schedule,
        observed,
        &bodies,
    );
    frame.age(&mut flow, updates, limits.timed, clock, observed, &bodies);
    frame.spread(&mut flow, updates, limits.spreads, &sky, observed, &bodies);
    frame.respond(
        &mut flow,
        updates,
        limits.responses,
        &sky,
        observed,
        &felt,
        &bodies,
    );
    // What is around the blocks that count.
    frame.sense(
        &mut flow,
        &mut updates.senses,
        limits.responses,
        Counts {
            players: &felt,
            lying: around.lying.as_deref_mut(),
            items: around.items.as_deref().map(|items| &items.0),
        },
        &bodies,
    );
    // And the structures around their cores.
    frame.match_structures(&mut flow, &mut updates.matches, limits.matches, &bodies);
    for started in frame.take_particles() {
        particles.ask(started);
    }
    for started in frame.take_sounds() {
        sounds.ask(started);
    }
    for (player, does) in frame.take_struck() {
        struck.add(player, does);
    }
    // What blocks keep of the fluids moves, then the fluids flow, and the blocks show what they hold.
    if let Some(fluids) = fluids.as_deref_mut() {
        let held = &mut Held {
            fluids,
            saves: &mut saves,
        };
        let areas = around.areas.as_deref();
        let reservoirs = &mut updates.reservoirs;
        frame.pour(&mut flow, reservoirs, held, areas, limits.reservoirs, clock);
    }
    {
        let _scope = FLOW.scope();
        frame.flow(&mut flow, &mut updates.flow, limits.flow, observed, &bodies);
    }
    if let Some(fluids) = fluids.as_deref_mut() {
        let held = &mut Held {
            fluids,
            saves: &mut saves,
        };
        let reservoirs = &mut updates.reservoirs;
        frame.show_fluids(
            &mut flow,
            reservoirs,
            held,
            limits.reservoirs,
            clock,
            &bodies,
        );
    }
    frame.note_rest(&blocks);
    {
        let _scope = SETTLE.scope();
        frame.settle(&mut flow, updates, limits.settle_budget(), &bodies);
    }
    // How strong the signals these changes touch are now (ADR 0075): nothing but what reads them follows
    // from it, at the next tick.
    frame.signal(
        &mut flow,
        updates,
        limits.signals,
        limits.responses.max_chain,
        observed,
    );
    frame.tell_trace(&flow, &mut updates.responses, &mut trace);
    frame.follow_senses(&world, &mut updates.senses);
    frame.follow_matches(&world, &mut updates.matches);
    frame.follow_movers(&world, &mut updates.movers);
    frame.follow_reservoirs(&world, &mut updates.reservoirs);
    {
        let _scope = WAKE.scope();
        frame.wake(&world, &blocks, &mut updates.flow, tick.0);
    }
    let told = TELL.scope();
    frame.schedule(&mut updates.scheduled, tick.0);
    frame.notice(
        &world,
        &blocks,
        &mut updates.responses,
        limits.responses,
        tick.0,
    );
    // The cached bytes of each changed chunk are old: whoever reads them next encodes them.
    frame.mark_stale(&mut stale);
    // The masks below a changed column; sent by `world::send_sky_changes` after this.
    frame.update_sky(&mut sky, &world, &blocks.0, &mut messages);
    // What is kept of the blocks that change with time follows the frame's changes, and how fast they
    // go what these changed around them.
    frame.judge_time(
        &world,
        &blocks,
        &sky,
        &mut updates.timed,
        limits.timed,
        clock,
        tick.0,
    );
    // And the cells these changes let a cover take, or take from it.
    frame.judge_spreads(
        &world,
        &blocks,
        &sky,
        &mut updates.spreads,
        limits.spreads,
        tick.0,
    );
    drop(told);
    let _kept = KEEP.scope();
    // Their stored rows ride this tick's batch, with the edits that changed them.
    saves.record_sky(sky.take_rows());
    saves.record_timed(updates.timed.take_writes());
    // The far view's surface (ADR 0046): the new tops of the changed columns, their tiles
    // dirty, and the rows whose stored row is known in this tick's batch too.
    if let Some(surface) = surface.as_deref_mut() {
        let _scope = KEEP_SURFACE.scope();
        frame.update_surface(surface, &world, &blocks, &sky, *tick);
        saves.record_surface(surface.take_writes());
    }
    let blocks_kept = KEEP_BLOCKS.scope();
    if let Some(data) = data.as_deref_mut() {
        frame.follow_block_data(data, &blocks, &mut saves);
    }
    if let Some(work) = work.as_deref_mut() {
        frame.follow_block_work(work, &blocks, &mut saves);
    }
    if let Some(fluids) = fluids.as_deref_mut() {
        frame.follow_block_fluids(fluids, &blocks, &mut saves);
    }
    drop(blocks_kept);
    let _scope = KEEP_JOURNAL.scope();
    frame.journal(&mut saves, world_limits.checkpoint_edits(), *tick);
}

/// The frame's changes to every connected client holding their chunk, then each editor its
/// acks: on the ordered `World` channel an editor sees the change of its edit before the
/// edit's ack. Then the frame's decisions to the binary that asked for them.
///
/// Nothing of a frame that never reached the journal ([`FrameEdits::is_unjournaled`]): a panic in
/// [`settle_edits`] is caught and this system runs all the same. Its changes sent, the next change
/// of the same chunk would be journaled after a hole, and the chunk refused when the world opens
/// again; the saves stop instead, and the players are told.
pub(crate) fn send_edit_results(
    mut frame: ResMut<'_, FrameEdits>,
    world: Res<'_, VoxelWorld>,
    mut stale: ResMut<'_, StaleChunks>,
    mut saves: ResMut<'_, ChunkSaves>,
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
    if frame.is_unjournaled() {
        // Whoever comes later is given the chunks as they are.
        frame.mark_stale(&mut stale);
        saves.halt("the changes of a tick failed before they were journaled");
        return;
    }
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
mod paid_tests;
#[cfg(test)]
mod tests;
