//! The edit systems of a frame, in stage `Intents` after the intent reader: the requests whose
//! tick has come applied ([`apply_edit_requests`]), their consequences settled and journaled
//! ([`settle_edits`]), then sent ([`send_edit_results`]). They pass one
//! [`FrameEdits`] along; the rules themselves are [`check_and_apply`](super::check_and_apply)'s.
//!
//! A server that is late simulates several ticks in one frame: the requests are then applied
//! after each of them ([`another_tick_follows`]), or the one a player made at the first would
//! come after the last (ADR 0070). What follows from them is still settled once a frame.

use std::collections::BTreeMap;

use crate::realm::{InRealm, MainState as _, RealmBlocks, Realms, Turns};
use bevy::ecs::query::QueryData;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_net::{Act, PlayerAction, WorldChannel};
use game_persistence::RealmId;
use game_profiler::Measure;
use game_protocol::{Edit, PlayerId, WorldToClient};
use game_sim::{
    Blocks, Bodies, BodyMotion, BodyState, HandsChange, Items, PlayModes, PlayerMode, Recipes,
    SimPos, Statuses, Tick, body_in, breaks_at_once, hands_of,
};
use game_voxel::{Aabb, BlockPos};
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, ControlledBy, MessageSender};

use super::means::{Means, Paying};
use super::stock::Purse;
use super::{
    Counts, CreatureWorks, Deed, EditContext, EditDecisionSink, EditHolds, EditJudge, EditLimiter,
    Editor, FlowContext, FrameEdits, Held, HeldEdit, HeldEdits, HeldRequest, Requester,
};
use crate::creatures::{CreatureLimits, Creatures, Kinds};
use crate::effects::{ParticlesAsked, SoundsAsked};
use crate::far::ServerSurface;
use crate::gauges::{Dead, boxes_of_living};
use crate::lying::Lying;
use crate::mechanisms::trace::MechanismTrace;
use crate::mechanisms::{
    BlockUpdates, BodiesStruck, Bounded, CollapseRules, MechanismLimits, TickBudget,
};
use crate::protected::{Areas, SafeSpawn};
use crate::rights::edit_rights;
use crate::rights::{Rights, ServerRights};
use crate::schedule::{ServerSet, Step};
use crate::session::{HostLink, LinkIdentity, SessionPlayer, Sessions};
use crate::streaming::{ChunkHolders, ChunkStream};
use crate::world::{
    BlockData, BlockDataLimits, BlockFluids, BlockWork, ChunkSaves, RealmChunks, RealmChunksItem,
    ServerSky, SpawnPoint, StaleChunks, WorldClock, WorldLimits,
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
    // They name cells of the land left. The numbers they came with stay known (`EditLimiter`).
    crate::realm::forgets_with_land::<HeldEdits>(app);
    app.init_main::<FrameEdits>()
        .init_resource::<EditJudge>()
        .init_main::<EditHolds>()
        .init_main::<CreatureWorks>()
        .add_systems(
            Update,
            (apply_edit_requests, settle_edits, send_edit_results)
            .chain()
            .in_set(ServerSet::Intents)
            // Every request of the frame read and queued first.
            .after(Step::ReadIntents)
            // Off while stopping: the world being saved stops changing.
            .run_if(crate::schedule::running),
        );
    app.add_systems(
        Update,
        // Every block of the frame changed, and the frame not emptied yet.
        wake_creatures
            .in_set(ServerSet::Intents)
            .after(settle_edits)
            .before(send_edit_results)
            .run_if(crate::schedule::running),
    );
    app.add_systems(
        FixedLast,
        apply_edit_requests
            .run_if(crate::schedule::running)
            .run_if(another_tick_follows),
    );
}

/// The creatures beside a cell the frame changed are moved again, and those around hear who was at work; those that asked
/// something of a block are answered, and the next are heard.
pub(crate) fn wake_creatures(
    mut realms: Realms<
        '_,
        '_,
        (
            &'static FrameEdits,
            Option<&'static mut Creatures>,
            &'static mut CreatureWorks,
        ),
    >,
) {
    for &realm in &*realms.numbers() {
        let Some((frame, Some(mut creatures), mut works)) = realms.get_mut(realm) else {
            continue;
        };
        let creatures = creatures.bypass_change_detection();
        creatures.wake_around(frame.changed_cells());
        for &player in frame.at_work() {
            creatures.hear_work(player);
        }
        let works = works.bypass_change_detection();
        for (work, done) in works.done.drain(..) {
            creatures.has_worked(&work, done);
        }
        // For the next frame.
        creatures.take_works(&mut works.asked);
    }
}

/// Whether this frame simulates one more tick after the one just simulated: the last one's
/// requests are applied in `Update`, once this frame's messages are read.
fn another_tick_follows(time: Res<'_, Time<Fixed>>) -> bool {
    time.overstep() >= time.timestep()
}

/// A player that may ask for an edit: where it is, its body, the link that plays it, who it is, its mode,
/// whether it is dead, its statuses, and the realm it is in.
type Asking = (
    &'static SimPos,
    Option<&'static BodyState>,
    Option<&'static ControlledBy>,
    Option<&'static SessionPlayer>,
    Option<&'static PlayerMode>,
    Has<Dead>,
    Option<&'static Statuses>,
    Option<&'static InRealm>,
);

/// A player that asks for an edit.
#[derive(Clone, Copy)]
struct Asker {
    entity: Entity,
    realm: RealmId,
    editor: Editor,
}

/// Who asks for the edits, and what each may do.
#[derive(SystemParam)]
pub(crate) struct Editors<'w, 's> {
    players: Query<'w, 's, Asking>,
    bodies: Res<'w, Bodies>,
    modes: PlayModes<'w>,
    sessions: Res<'w, Sessions>,
    server: Option<Res<'w, ServerRights>>,
    kinds: Option<Res<'w, Kinds>>,
}

impl Editors<'_, '_> {
    /// The player of `link`, known by `identity`, with what the link's `rights` and its mode allow it; `None` for
    /// a dead one, which edits nothing.
    fn of(
        &self,
        link: Entity,
        identity: Option<&LinkIdentity>,
        rights: Option<&Rights>,
        now: Tick,
    ) -> Option<Asker> {
        let player = self.sessions.player_of_link(link, identity, |entity| {
            let (_, _, owner, ..) = self.players.get(entity).ok()?;
            owner.map(|owner| owner.owner)
        })?;
        let (pos, body, _, session, mode, dead, statuses, realm) = self.players.get(player).ok()?;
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
        Some(Asker {
            entity: player,
            realm: realm.copied().unwrap_or_default().0,
            editor,
        })
    }

    /// The boxes of the players of `realm`, in which no block is placed.
    fn bodies(&self, realm: RealmId) -> Vec<Aabb> {
        let players = self.players.iter();
        let players = players.filter(|(.., there)| there.copied().unwrap_or_default().0 == realm);
        let players = players.map(|(at, body, .., dead, _, _)| (at, body, dead));
        boxes_of_living(&self.bodies, players)
    }

    /// The boxes of the `creatures` around `at`, in which no block is placed either.
    fn creatures_near<'a>(
        &'a self,
        creatures: Option<&'a Creatures>,
        at: BlockPos,
    ) -> impl Iterator<Item = Aabb> + 'a {
        (creatures.zip(self.kinds.as_deref()))
            .into_iter()
            .flat_map(move |(creatures, kinds)| creatures.boxes_near(at, kinds, &self.bodies))
    }
}

/// What the edits of a frame read and change of the realm they are made in.
#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct EditedLand {
    frame: &'static mut FrameEdits,
    chunks: RealmChunks,
    updates: &'static BlockUpdates,
    holds: &'static mut EditHolds,
    trace: &'static MechanismTrace,
    /// The data a block placed out of a hand brings.
    block_data: Option<&'static mut BlockData>,
    /// Who may keep an edit from being made.
    areas: Option<&'static Areas>,
    creatures: Option<&'static Creatures>,
}

/// Applies the edit requests whose tick has come ([`HeldEdits`]), link by link in arrival order,
/// through the edit rules (refusing everything while the world cannot be saved), each accepted
/// break followed by the collapse it may bring (ADR 0045). This runs after the tick is simulated,
/// so the players stand where the client that asked saw its own at that tick. The editor is the
/// link's own player ([`Sessions::player_of_link`]), never a message field; what it may do comes
/// from the link's rights (ADR 0041; unknown rights allow nothing). It is made in the realm its player is in
/// (ADR 0109): no message names one.
///
/// What a player mines, and each block it breaks, places or uses, is put on it for the others to see
/// ([`PlayerAction`], ADR 0074).
pub(crate) fn apply_edit_requests(
    mut realms: Realms<'_, '_, EditedLand>,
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
    blocks: Res<'_, Blocks>,
    tick: Res<'_, Tick>,
    world_limits: Res<'_, WorldLimits>,
    limits: Res<'_, MechanismLimits>,
    mut saves: ResMut<'_, ChunkSaves>,
    mut collapse_rules: Option<ResMut<'_, CollapseRules>>,
    decision_sink: Option<Res<'_, EditDecisionSink>>,
    mut purse: Purse<'_, '_>,
    mut judge: ResMut<'_, EditJudge>,
    // What the data of a block placed is held to, and what items make of blocks.
    data_limits: Option<Res<'_, BlockDataLimits>>,
    recipes: Option<Res<'_, Recipes>>,
) {
    let limits = limits.clamped();
    let open = realms.numbers();
    for &realm in &*open {
        if let Some(mut land) = realms.get_mut(realm) {
            // The decisions when a binary asked for them (the `game` binary's
            // inspector).
            (land.frame).open(!saves.accepts_edits(), decision_sink.is_some());
            land.frame.follow_trace(land.trace);
        }
    }
    // For each realm, the box of every player there, built at the frame's first edit request there only, how many
    // they are, and after them those of the creatures around the edit under way.
    let mut bodies: BTreeMap<RealmId, (Vec<Aabb>, usize)> = BTreeMap::new();
    for (link, mut limiter, mut held, rights, host, identity) in &mut links {
        // One whose realm is not open edits nothing: refused as a link without a player.
        let of = |link| {
            (editors.of(link, identity, rights, *tick))
                .filter(|asker| open.binary_search(&asker.realm).is_ok())
        };
        let mut asking = None;
        // Tick by tick: what is in its hand, and what that changes, counts while it is so.
        if let Some(tool) = limiter.mines_with() {
            let by = *asking.get_or_insert_with(|| of(link));
            let (player, editor) = by.map(|by| (by.entity, by.editor)).unzip();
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
            let asker = *asking.get_or_insert_with(|| of(link));
            let (player, mut editor) = asker.map(|by| (by.entity, by.editor)).unzip();
            let realm = asker.map_or(RealmId::MAIN, |asker| asker.realm);
            let Some(land) = realms.get_mut(realm) else {
                continue;
            };
            let EditedLandItem {
                mut frame,
                chunks,
                updates,
                mut holds,
                mut block_data,
                areas,
                creatures,
                ..
            } = land;
            let RealmChunksItem {
                mut world,
                mut messages,
                mut residency,
            } = chunks;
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
                        .and_then(|(item, items)| Some((item, items.get(item)?.tools.clone())))
                        .filter(|(_, tools)| !tools.is_empty());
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
            let (bodies, players) = bodies.entry(realm).or_insert_with(|| {
                let players = editors.bodies(realm);
                let count = players.len();
                (players, count)
            });
            bodies.truncate(*players);
            bodies.extend(editors.creatures_near(creatures, edit.targeted()));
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
            // An item may say how far it places.
            if let (Some(editor), Edit::Place { block, .. }) = (&mut editor, edit) {
                let asks = purse.asking(player, block).zip(items.as_deref());
                let range = asks.and_then(|(asks, items)| items.get(asks.kind)?.placing.range);
                if let Some(reach) = range {
                    editor.body = editor.hands.on(BodyMotion {
                        reach,
                        ..editor.body
                    });
                }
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
            // Before anything changes: what the edit is made with, and whether that can be paid.
            let room = block_data.as_deref().zip(data_limits.as_deref());
            let kinds = items.as_deref().map(|items| &items.0);
            let means = Means::read(
                &ctx,
                edit,
                (player, editor),
                &limiter,
                (&purse, kinds),
                room,
            );
            let from = Requester {
                link,
                host,
                editor,
                asked_at,
                unmet: means.unmet(),
                areas,
                // The scripts hear of the main realm alone.
                judge: (judge.0.as_deref_mut()).filter(|_| realm == RealmId::MAIN),
                holds: Some(&mut holds),
                limiter: &mut limiter,
            };
            let first = frame.records.len();
            // Refused, the world is as it was. Granted, the edit is made: nothing below refuses it or puts it
            // back, each step only takes or notes what follows from it, in this order.
            let applied = frame.request(&mut ctx, &mut messages, from, seq, edit);
            if let Some(applied) = &applied {
                frame.note_edit(&blocks, edit, applied, first);
            }
            if let (Some(applied), Some(editor)) = (&applied, editor) {
                // Of the chunk as the whole edit left it: there is one, or it was refused.
                let revision = messages.revision(applied.pos.chunk()).unwrap_or_default();
                frame.did(Deed::of(edit, editor.player, applied, revision));
            }
            if let Some((applied, player)) = applied.as_ref().zip(player) {
                holds.follow(edit, applied, player, means.works(), ctx.world);
            }
            // Granted or not, a break is the end of a mining: refused, its client starts again.
            if breaks {
                show(Act::Nothing, applied.is_some());
            } else if applied.is_some()
                && let Some(action) = action.as_mut()
            {
                action.used = action.used.wrapping_add(1);
            }
            if let (Some(applied), Some(by)) = (&applied, player.zip(editor)) {
                let mut with = Paying {
                    purse: &mut purse,
                    items: items.as_deref().map(|items| &items.0),
                    block_data: block_data.as_deref_mut(),
                    saves: &mut saves,
                    realm,
                    now: *tick,
                };
                means.pay(&mut frame, &blocks, applied, by, &mut with);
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

/// A player in the world: where it is, who it is, the link that plays it, its mode, whether it is dead, and the
/// realm it is in.
type Standing = (
    &'static SimPos,
    Option<&'static BodyState>,
    &'static SessionPlayer,
    Option<&'static ControlledBy>,
    Option<&'static PlayerMode>,
    Has<Dead>,
    &'static InRealm,
);

/// The players of a realm, for its blocks.
#[derive(Default)]
struct Present {
    /// The boxes of those that blocks do not close on.
    bodies: Vec<Aabb>,
    /// The players blocks feel (ADR 0058), each with its box: those who may interact, as for a
    /// press (ADR 0041). A step is an interaction made with the feet: whoever may press nothing
    /// would else open with a plate what they may not open by hand. No link, unknown rights, or dead:
    /// not felt.
    felt: Vec<(PlayerId, Aabb)>,
}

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
    /// Those of each realm with a player.
    fn by_realm(&self) -> BTreeMap<RealmId, Present> {
        let mut realms: BTreeMap<RealmId, Present> = BTreeMap::new();
        for (at, body, session, link, mode, dead, realm) in &self.players {
            if dead {
                continue;
            }
            let present = realms.entry(realm.0).or_default();
            let within = self.bodies.of(body).aabb(at.0);
            present.bodies.push(within);
            if self.may_interact(link, mode) {
                present.felt.push((session.player, within));
            }
        }
        realms
    }

    fn may_interact(&self, link: Option<&ControlledBy>, mode: Option<&PlayerMode>) -> bool {
        let rights = link.and_then(|link| self.rights.get(link.owner).ok());
        edit_rights(self.server.as_deref(), rights, self.modes.rules(mode)).1
    }
}

/// What the settling of a frame reads and changes of a realm.
#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct SettledLand {
    frame: &'static mut FrameEdits,
    chunks: RealmChunks,
    updates: &'static mut BlockUpdates,
    holders: &'static ChunkHolders,
    trace: &'static mut MechanismTrace,
    followers: Followers,
    around: LiesAround,
}

/// What follows the changes of a realm: the chunks whose bytes are to be made again, the open sky, the
/// far view's surface, and what its blocks keep.
#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct Followers {
    stale: &'static mut StaleChunks,
    sky: &'static mut ServerSky,
    surface: Option<&'static mut ServerSurface>,
    data: Option<&'static mut BlockData>,
    work: Option<&'static mut BlockWork>,
    fluids: Option<&'static mut BlockFluids>,
    holds: Option<&'static mut EditHolds>,
    particles: &'static mut ParticlesAsked,
    sounds: &'static mut SoundsAsked,
}

/// What lies in a realm, for the blocks that count it; and the areas mods protect and the place around its spawn
/// point, for the blocks that move a fluid by themselves and for what creatures do to blocks.
#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct LiesAround {
    lying: Option<&'static mut Lying>,
    areas: Option<&'static Areas>,
    spawn: Option<&'static SpawnPoint>,
    works: Option<&'static mut CreatureWorks>,
}

/// What settles the same way in every realm.
#[derive(SystemParam)]
pub(crate) struct SettlesBy<'w> {
    blocks: Res<'w, Blocks>,
    items: Option<Res<'w, Items>>,
    world_limits: Res<'w, WorldLimits>,
    limits: Res<'w, MechanismLimits>,
    creatures: Option<Res<'w, CreatureLimits>>,
    safe_spawn: Option<Res<'w, SafeSpawn>>,
    tick: Res<'w, Tick>,
    clock: Res<'w, WorldClock>,
}

/// Every frame, edits or not, in each realm: what time does, the changes' consequences (blocks losing their support
/// or coming down, the queued cascade and the support catch-up, within the tick's budgets), each
/// changed chunk marked stale (its bytes are made when read), the open sky and the far view's surface
/// brought up to date, then the frame journaled before anything is sent (committed with this tick,
/// `commit_chunk_saves`).
///
/// The budgets are the tick's, not each realm's: what one leaves is the next one's, and each tick begins one realm
/// further, so that a busy one holds back no other for good.
pub(crate) fn settle_edits(
    mut realms: Realms<'_, '_, SettledLand>,
    standings: Standings<'_, '_>,
    by: SettlesBy<'_>,
    mut saves: ResMut<'_, ChunkSaves>,
    mut struck: ResMut<'_, BodiesStruck>,
    mut turns: Local<'_, Turns>,
) {
    let players = standings.by_realm();
    let nobody = Present::default();
    let mut budget = by.limits.clamped().of_a_tick();
    for realm in turns.of(&realms) {
        if let Some(land) = realms.get_mut(realm) {
            let present = players.get(&realm).unwrap_or(&nobody);
            let saves = (&mut *saves, realm);
            settle_land(land, present, &by, &mut budget, saves, &mut struck);
        }
    }
}

/// Settles the frame of one realm, `budget` being what the tick has left.
fn settle_land(
    land: SettledLandItem<'_, '_>,
    Present { bodies, felt }: &Present,
    by: &SettlesBy<'_>,
    budget: &mut TickBudget,
    (saves, realm): (&mut ChunkSaves, RealmId),
    struck: &mut BodiesStruck,
) {
    let SettledLandItem {
        mut frame,
        chunks,
        mut updates,
        holders,
        mut trace,
        followers,
        mut around,
    } = land;
    let RealmChunksItem {
        mut world,
        mut messages,
        mut residency,
    } = chunks;
    let FollowersItem {
        mut stale,
        mut sky,
        mut surface,
        mut data,
        mut work,
        mut fluids,
        mut holds,
        mut particles,
        mut sounds,
    } = followers;
    let SettlesBy {
        blocks,
        world_limits,
        limits,
        tick,
        clock,
        ..
    } = by;
    let limits = limits.clamped();
    frame.begin_settling();
    frame.follow_trace(&trace);
    frame.note_rest(blocks);
    // The changes blocks were owed by now (ADR 0052), those time makes (ADR 0053), the cells covers take
    // (ADR 0060), what blocks answer to what happened to them (ADR 0058), then the fluids whose turn has come (ADR 0047), before the
    // blocks settle: what they make is a change of this frame.
    let updates = &mut *updates;
    let clock = clock.ticks();
    frame.arrive(&world, blocks, updates);
    let mut flow = FlowContext {
        world: &mut world,
        registry: blocks,
        residency: &mut residency,
        caps: world_limits.modified_caps(),
        messages: &mut messages,
        now: tick.0,
    };
    let observed = |chunk| holders.is_held(chunk);
    for asked in
        (holds.as_deref_mut()).map_or_else(Vec::new, |holds| std::mem::take(&mut holds.turned))
    {
        frame.turn_block(&mut flow, bodies, asked);
    }
    if let Some(works) = (around.works.as_deref_mut()).filter(|works| !works.asked.is_empty()) {
        let changes = (by.creatures.as_deref()).is_none_or(|limits| limits.change_blocks);
        let (areas, spawn) = (around.areas, around.spawn);
        let safe = by.safe_spawn.as_deref().copied().unwrap_or_default();
        let may = |at: BlockPos, using: bool| {
            let free = !safe.is_around(spawn, at);
            changes && free && !areas.is_some_and(|it| it.forbids(None, at, using))
        };
        let kept = holds.as_deref().map(|holds| &holds.blocks);
        frame.work_for_creatures(&mut flow, bodies, works, may, kept);
    }
    frame.fire(
        &mut flow,
        &mut updates.scheduled,
        &mut budget.schedule,
        observed,
        bodies,
    );
    frame.age(
        &mut flow,
        updates,
        &mut budget.timed,
        clock,
        observed,
        bodies,
    );
    frame.spread(
        &mut flow,
        updates,
        &mut budget.spreads,
        &sky,
        observed,
        bodies,
    );
    frame.respond(
        &mut flow,
        updates,
        &mut budget.responses,
        &sky,
        observed,
        felt,
        bodies,
    );
    // What is around the blocks that count.
    frame.sense(
        &mut flow,
        &mut updates.senses,
        &mut budget.senses,
        Counts {
            players: felt,
            lying: around.lying.as_deref_mut(),
            items: by.items.as_deref().map(|items| &items.0),
        },
        bodies,
    );
    // And the structures around their cores.
    frame.match_structures(&mut flow, &mut updates.matches, &mut budget.matches, bodies);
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
            saves: saves.of_mut(realm),
        };
        let areas = around.areas;
        let reservoirs = &mut updates.reservoirs;
        frame.pour(&mut flow, reservoirs, held, areas, &mut budget.pours, clock);
    }
    {
        let _scope = FLOW.scope();
        frame.flow(
            &mut flow,
            &mut updates.flow,
            &mut budget.flow,
            observed,
            bodies,
        );
    }
    if let Some(fluids) = fluids.as_deref_mut() {
        let held = &mut Held {
            fluids,
            saves: saves.of_mut(realm),
        };
        let reservoirs = &mut updates.reservoirs;
        frame.show_fluids(
            &mut flow,
            reservoirs,
            held,
            &mut budget.shows,
            clock,
            bodies,
        );
    }
    frame.note_rest(blocks);
    {
        let _scope = SETTLE.scope();
        frame.settle(&mut flow, updates, &mut budget.settle, bodies);
    }
    // How strong the signals these changes touch are now (ADR 0075): nothing but what reads them follows
    // from it, at the next tick.
    frame.signal(
        &mut flow,
        updates,
        &mut budget.signals,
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
        frame.wake(&world, blocks, &mut updates.flow, tick.0);
    }
    let told = TELL.scope();
    frame.schedule(&mut updates.scheduled, tick.0);
    frame.notice(
        &world,
        blocks,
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
        blocks,
        &sky,
        &mut updates.timed,
        &mut budget.timed,
        clock,
        tick.0,
    );
    // And the cells these changes let a cover take, or take from it.
    frame.judge_spreads(
        &world,
        blocks,
        &sky,
        &mut updates.spreads,
        &mut budget.spreads,
        tick.0,
    );
    drop(told);
    let _kept = KEEP.scope();
    // Their stored rows ride this tick's batch, with the edits that changed them.
    saves.of_mut(realm).record_sky(sky.take_rows());
    saves
        .of_mut(realm)
        .record_timed(updates.timed.take_writes());
    // The far view's surface (ADR 0046): the new tops of the changed columns, their tiles
    // dirty, and the rows whose stored row is known in this tick's batch too.
    if let Some(surface) = surface.as_deref_mut() {
        let _scope = KEEP_SURFACE.scope();
        frame.update_surface(surface, &world, blocks, &sky, **tick);
        saves.record_surface(surface.take_writes(realm));
    }
    let blocks_kept = KEEP_BLOCKS.scope();
    let mut kept = saves.of_mut(realm);
    if let Some(data) = data.as_deref_mut() {
        frame.follow_block_data(data, blocks, &mut kept);
    }
    if let Some(work) = work.as_deref_mut() {
        frame.follow_block_work(work, blocks, &mut kept);
    }
    if let Some(fluids) = fluids.as_deref_mut() {
        frame.follow_block_fluids(fluids, blocks, &mut kept);
    }
    drop(blocks_kept);
    let _scope = KEEP_JOURNAL.scope();
    frame.journal(
        &mut saves.of_mut(realm),
        world_limits.checkpoint_edits(),
        **tick,
    );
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
    mut realms: Realms<
        '_,
        '_,
        (
            &'static mut FrameEdits,
            &'static RealmBlocks,
            &'static mut StaleChunks,
        ),
    >,
    mut saves: ResMut<'_, ChunkSaves>,
    mut senders: Query<
        '_,
        '_,
        (
            &mut MessageSender<WorldToClient>,
            Option<&ChunkStream>,
            Option<&InRealm>,
        ),
        (With<ClientOf>, With<Connected>),
    >,
    mut decision_sink: Option<ResMut<'_, EditDecisionSink>>,
) {
    for &realm in &*realms.numbers() {
        let Some((mut frame, world, mut stale)) = realms.get_mut(realm) else {
            continue;
        };
        // Taken: a frame is sent once, and the next starts empty.
        let mut frame = std::mem::take(&mut *frame);
        if frame.is_unjournaled() {
            // Whoever comes later is given the chunks as they are.
            frame.mark_stale(&mut stale);
            saves.halt("the changes of a tick failed before they were journaled");
            continue;
        }
        // Whose client is shown this realm: the same place of another is another chunk.
        let here = |shown: Option<&InRealm>| shown.copied().unwrap_or_default().0 == realm;
        // ponytail: no disconnection past a rejection threshold yet: lightyear 0.31.0 does not
        // reliably disconnect a single client (#1812, barrier X1). The counters are there for it.
        if frame.has_changes() {
            for (mut sender, stream, shown) in &mut senders {
                for change in frame.changes_for(stream.filter(|_| here(shown))) {
                    sender.send::<WorldChannel>(change);
                }
            }
        }
        let acks: Vec<_> = frame
            .acks(world, |link, chunk| {
                senders.get(link).is_ok_and(|(_, stream, shown)| {
                    here(shown) && stream.is_some_and(|stream| stream.holds(chunk))
                })
            })
            .collect();
        for (link, ack) in acks {
            if let Ok((mut sender, ..)) = senders.get_mut(link) {
                sender.send::<WorldChannel>(ack);
            }
        }
        if let Some(sink) = decision_sink.as_mut() {
            for decision in frame.take_decisions() {
                (sink.0)(&decision);
            }
        }
    }
}

#[cfg(test)]
mod paid_tests;
#[cfg(test)]
mod realm_tests;
#[cfg(test)]
mod tests;
