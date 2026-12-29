//! Chunks and block changes pushed by the server (ADR 0014) into the client's `VoxelWorld`
//! and the meshing queue, and the acks that settle the client's predicted edits. The client
//! never asks for a chunk; it stores what it receives, after checking it, and acknowledges
//! how many it applied (`ChunkAck`, the server's flow control).
//!
//! Arrivals are time-boxed (stage 1 of
//! `research_notes/Rendering performance/view_distance_scaling.md`): every message lightyear
//! received this frame goes into the [`WorldInbox`] (lightyear drops what is not read by
//! `Last`), which is applied strictly in order under `MeshingSettings::arrival_budget_ms`
//! (at least `min_arrivals_per_frame` messages a frame); the rest waits for the next frame,
//! so a window of chunks never lands in one frame at a large view distance. Unloads are
//! deferred further: see [`WorldInbox`].

mod arrivals;
mod decode;
mod inbox;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_net::IntentChannel;
use game_profiler::{Measure, now};
use game_protocol::{
    ClientIntent, ItemBroke, LyingEvent, ParticlesStarted, SoundStarted, WorldToClient,
};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{Cell, ChunkPos, ChunkRevision};
use lightyear::prelude::{MessageReceiver, MessageSender};

use crate::console::{CommandNamesArrived, CommandReplied};
use crate::net::connection::ConnectionSettings;
use crate::net::edit_trace::EditTrace;
use crate::net::edits::PredictedEdits;
use crate::net::view_distance::{GrantedViewDistance, most_chunks_held};
use crate::player::control::PlayersHarmPlayers;
use crate::skies::biomes::BiomeMaps;
use crate::skies::cover::SkyAbove;
use crate::terrain::chunks::ChunkMeshes;
use crate::terrain::fall::StructureFell;
use crate::terrain::fall::columns::DropContext;
use crate::terrain::light::{LightWorker, TerrainLight};
use crate::terrain::meshing::{ArrivalPacing, MeshingSettings, Together};

use arrivals::{Arrivals, Layer, chunk_acks, put_back};
pub use decode::{ChunkError, decode_cells};
use inbox::Received;
pub use inbox::WorldInbox;

static APPLY: Measure = Measure::new("world.messages");

/// Why the client leaves a server that would fill its memory.
const TOO_MUCH_WORLD: &str = "mossholm.lost.too_much_world";

/// The most effects the server starts in a frame, and the most sounds.
const MOST_TOLD: usize = 256;

/// What the server had start since the last frame: effects of particles ([`ParticlesTold`]), sounds
/// ([`SoundsTold`]), or what the packs say of items that broke ([`BreaksTold`]).
#[derive(Resource, Debug)]
pub struct Told<T: Send + Sync + 'static>(Vec<T>);

pub type ParticlesTold = Told<ParticlesStarted>;
pub type SoundsTold = Told<SoundStarted>;
pub type BreaksTold = Told<ItemBroke>;

// Not derived: it would ask the same of `T`.
impl<T: Send + Sync + 'static> Default for Told<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: Send + Sync + 'static> Told<T> {
    /// Past [`MOST_TOLD`] in a frame, it does not start, whatever the server says.
    pub fn add(&mut self, started: T) {
        if self.0.len() < MOST_TOLD {
            self.0.push(started);
        }
    }

    pub fn take(&mut self) -> Vec<T> {
        std::mem::take(&mut self.0)
    }
}

/// What happened to the stacks that lie in the world since the last frame (ADR 0091), in order: none may be
/// left out, or the client would keep one that is gone. Taken each frame by `crate::lying`, and as long as
/// the messages a frame applies.
#[derive(Resource, Default, Debug)]
pub struct LyingTold(pub Vec<LyingEvent>);

pub fn plugin(app: &mut App) {
    // Every frame: lightyear drops unread messages in `Last`.
    app.init_resource::<ChunkRevisions>()
        .init_resource::<BiomeMaps>()
        .init_resource::<SkyAbove>()
        .init_resource::<PredictedEdits>()
        .init_resource::<WorldInbox>()
        .init_resource::<ConnectionSettings>()
        // Command replies, for the console (read only by the windowed client's).
        .add_message::<CommandReplied>()
        .add_message::<CommandNamesArrived>()
        // Not before the handshake installs the registry.
        .add_systems(
            Update,
            (apply_world_messages, settle_unanswered_edits)
                .chain()
                .run_if(resource_exists::<Blocks>)
                .in_set(crate::schedule::ClientSet::Receive),
        );
}

/// The revision of every chunk the client holds, and the chunks known to have missed a
/// change. A `BlockChanged` must carry the held revision + 1: the single ordered `World`
/// channel makes a gap a server bug, never reordering.
#[derive(Resource, Default, Debug)]
pub struct ChunkRevisions {
    held: HashMap<ChunkPos, Held>,
    /// The memory they take: the sum of [`Held::bytes`].
    bytes: usize,
    /// Chunks that skipped a revision: their content may be wrong until the server sends them
    /// again. The client never asks for a chunk (INV-18).
    // ponytail: only logged and recorded; nothing resends the chunk yet. ADR 0014 wants a
    // disconnection (reconnect = clean reload).
    stale: HashSet<ChunkPos>,
}

/// A chunk the client holds.
#[derive(Clone, Copy, Debug)]
struct Held {
    revision: ChunkRevision,
    /// The memory its blocks take ([`chunk_bytes`]).
    bytes: usize,
}

/// About what a held chunk costs whatever is in it: its entries in the maps of the world, the
/// light and the meshing queue, and the shared boxes they point to.
const CHUNK_OVERHEAD: usize = 512;

/// The memory chunk `pos` of `world` takes, its light left out (`TerrainLight::heap_bytes`).
fn chunk_bytes(world: &VoxelWorld, pos: ChunkPos) -> usize {
    let layers = [
        world.shared_chunk(pos),
        world.second_layer(pos),
        world.fluid_layer(pos),
    ];
    let cells: usize = layers
        .iter()
        .flatten()
        .map(|layer| layer.heap_bytes())
        .sum();
    CHUNK_OVERHEAD + cells
}

impl ChunkRevisions {
    /// Chunk `pos` is held at `revision`, as `world` has it now.
    fn hold(&mut self, pos: ChunkPos, revision: ChunkRevision, world: &VoxelWorld) {
        let bytes = chunk_bytes(world, pos);
        self.bytes += bytes;
        if let Some(old) = self.held.insert(pos, Held { revision, bytes }) {
            self.bytes -= old.bytes;
        }
    }

    /// Chunk `pos` is held no more.
    fn forget(&mut self, pos: ChunkPos) {
        if let Some(old) = self.held.remove(&pos) {
            self.bytes -= old.bytes;
        }
        self.stale.remove(&pos);
    }

    /// The chunks marked stale (tests).
    #[cfg(test)]
    pub(crate) fn stale(&self) -> &HashSet<ChunkPos> {
        &self.stale
    }

    /// The revision held of chunk `pos`, if it is held.
    pub fn get(&self, pos: ChunkPos) -> Option<ChunkRevision> {
        self.held.get(&pos).map(|held| held.revision)
    }
}

/// What to do with a `BlockChanged` of revision `received` for a chunk held at `held`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RevisionCheck {
    /// `held + 1`: apply.
    Next,
    /// Same or older (`received - held` is 0 or in the upper half of the `u32` circle): ignore.
    Old,
    /// Newer than `held + 1`: changes were missed. Apply it (it is the server's latest block
    /// there) and mark the chunk stale.
    Gap,
}

impl RevisionCheck {
    pub fn of(held: ChunkRevision, received: ChunkRevision) -> Self {
        match received.0.wrapping_sub(held.0) {
            1 => Self::Next,
            d if d == 0 || d > u32::MAX / 2 => Self::Old,
            _ => Self::Gap,
        }
    }
}

/// The world as the client holds it: the server's blocks, their revisions, and the player's edits
/// shown over them until it answers.
#[derive(SystemParam)]
pub(crate) struct HeldWorld<'w> {
    world: ResMut<'w, VoxelWorld>,
    revisions: ResMut<'w, ChunkRevisions>,
    biomes: ResMut<'w, BiomeMaps>,
    above: ResMut<'w, SkyAbove>,
    predicted: ResMut<'w, PredictedEdits>,
    trace: Option<ResMut<'w, EditTrace>>,
}

/// What the server says beside the blocks, passed on to whoever shows it.
#[derive(SystemParam)]
pub(crate) struct News<'w> {
    replies: MessageWriter<'w, CommandReplied>,
    command_names: MessageWriter<'w, CommandNamesArrived>,
    fell: MessageWriter<'w, StructureFell>,
}

/// Applies the server's world messages in order, under the frame's arrival budget (the rest
/// waits in the [`WorldInbox`]): a valid chunk replaces the client's copy (and the
/// predictions in it), cancels a pending unload of it and is queued for meshing with its
/// neighbours once its light is published (`terrain::light`); an invalid one is logged and dropped; an unload is recorded, then done a few per
/// frame. A block id outside the registry (the server's), in a chunk, a block
/// change or an edit refusal, is invalid server data: applying stops at that message, the
/// rest of the inbox is dropped and the client disconnects itself. So it does when the server
/// goes past what an honest one leaves with it: more chunks than the view
/// distance it granted holds ([`most_chunks_held`]), or more memory than
/// `MeshingSettings::max_world_mib`. A block change is
/// checked (revision, world bounds, known id) and shown unless a predicted edit covers the
/// cell; an edit ack ends predictions and puts back the server's block where none is left.
/// The chunks a change shows on are meshed off the frame and shown together; an ack that puts
/// blocks back remeshes at once, as the edit did. A view distance answer becomes the
/// [`GrantedViewDistance`].
///
/// Every `ChunkData` applied, valid or not, is acknowledged: one `ChunkAck` per link and
/// frame with their count, so the server's in-flight window never leaks a slot.
pub(crate) fn apply_world_messages(
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &mut MessageReceiver<WorldToClient>,
            Option<&mut MessageSender<ClientIntent>>,
        ),
    >,
    mut inbox: ResMut<'_, WorldInbox>,
    settings: Res<'_, MeshingSettings>,
    held: HeldWorld<'_>,
    blocks: Res<'_, Blocks>,
    mut granted: ResMut<'_, GrantedViewDistance>,
    news: News<'_>,
    mut chunks: ChunkMeshes<'_, '_>,
    mut light: ResMut<'_, LightWorker>,
    terrain_light: Res<'_, TerrainLight>,
    mut commands: Commands<'_, '_>,
    falling: DropContext<'_>,
) {
    let HeldWorld {
        mut world,
        mut revisions,
        mut biomes,
        mut above,
        mut predicted,
        mut trace,
    } = held;
    let News {
        mut replies,
        mut command_names,
        mut fell,
    } = news;
    let _scope = APPLY.scope();
    let received = now();
    for (link, mut receiver, _) in &mut links {
        for message in receiver.receive() {
            inbox.queue.push(link, received, message);
        }
    }
    if inbox.queue.bytes > settings.max_inbox_bytes()
        && let Some(&Received { link, .. }) = inbox.queue.messages.back()
    {
        error!(
            waiting = inbox.queue.messages.len(),
            bytes = inbox.queue.bytes,
            "the server sends far more than its window allows: disconnecting"
        );
        inbox.queue.refuse(link, TOO_MUCH_WORLD, &mut commands);
        return;
    }
    // Chunks applied per link: few links (one), a `Vec` is enough.
    let mut acks: Vec<(Entity, usize)> = Vec::new();
    // A plain `&mut`, not the `ResMut` wrapper: lets the borrow checker split its fields (the
    // queue is read here while `arrivals` holds the unloads).
    let inbox = &mut *inbox;
    let mut arrivals = Arrivals {
        world: world.reborrow(),
        registry: &blocks,
        revisions: &mut revisions,
        biomes: &mut biomes,
        above: &mut above,
        predicted: predicted.reborrow(),
        trace: trace.as_mut().map(ResMut::reborrow),
        unloads: &mut inbox.unloads,
        fall: &mut inbox.fall,
        fell: Vec::new(),
        light: &mut light,
        remesh: BTreeSet::new(),
        remesh_later: Together::default(),
        most_together: settings.max_shown_together(),
        loaded: 0,
        changed: 0,
        dropped: 0,
        gaps: 0,
        unknown_block: None,
        too_much: false,
    };
    let mut invalid_from = None;
    let mut too_much_from = None;
    // What the blocks may take: the light has its share already.
    let most_bytes = settings
        .max_world_bytes()
        .saturating_sub(terrain_light.heap_bytes());
    let pacing = ArrivalPacing::new(&settings);
    let started = Instant::now();
    let mut applied = 0;
    while pacing.light_allows(arrivals.light.backlog()) && pacing.allows(applied, started.elapsed())
    {
        // Room is still being made: the unloads below and the light thread go first.
        let over = arrivals.revisions.bytes > most_bytes;
        if over && (!arrivals.unloads.is_empty() || arrivals.light.backlog() > 0) {
            break;
        }
        let Some(Received { link, at, message }) = inbox.queue.pop() else {
            break;
        };
        if over && !matches!(message, WorldToClient::ChunkUnload { .. }) {
            too_much_from = Some(link);
            break;
        }
        applied += 1;
        // A fall's changes come together, right after it: anything else ends it.
        if !matches!(message, WorldToClient::BlocksChanged { .. }) {
            arrivals.close_fall();
        }
        // The falls and pushes of a tick come together, right before their changes.
        if !matches!(
            message,
            WorldToClient::ColumnsFell { .. } | WorldToClient::BlocksPushed { .. }
        ) {
            chunks.drops.told_all();
        }
        match message {
            WorldToClient::ChunkData {
                pos,
                revision,
                payload,
                parts,
                sky,
                fluids,
                biomes,
            } => {
                match acks.iter_mut().find(|(l, _)| *l == link) {
                    Some((_, count)) => *count += 1,
                    None => acks.push((link, 1)),
                }
                let layers = [parts.as_ref(), fluids.as_ref()];
                let most = most_chunks_held(*granted);
                arrivals.chunk_data(pos, revision, &payload, layers, sky, &biomes, most);
                arrivals.light.received(pos, at);
            }
            // ADR 0042: the columns the sky reaches above a held chunk changed.
            WorldToClient::SkyChanged { pos, sky } => arrivals.sky_changed(pos, sky),
            // Of a chunk not held, there is nothing to do.
            WorldToClient::ChunkUnload { pos } => {
                if arrivals.revisions.held.contains_key(&pos) {
                    arrivals.unloads.insert(pos);
                }
            }
            WorldToClient::BlockChanged {
                pos,
                block,
                revision,
            } => arrivals.cell_changed(pos, Cell::single(block), revision),
            WorldToClient::CellChanged {
                pos,
                first,
                second,
                revision,
            } => arrivals.cell_changed(pos, Cell { first, second }, revision),
            WorldToClient::BlocksChanged {
                chunk,
                revision,
                cells,
            } => arrivals.cells_changed(chunk, revision, cells.as_slice(), Layer::Blocks),
            // ADR 0047: the server's flow; the blocks stay.
            WorldToClient::FluidsChanged {
                chunk,
                revision,
                cells,
            } => arrivals.cells_changed(chunk, revision, cells.as_slice(), Layer::Fluids),
            // ADR 0045: the changes that follow remove what fell; the fall's animation is not made
            // yet.
            WorldToClient::StructureCollapsed { cut, toward, seed } => {
                debug!(?cut, ?toward, "a structure collapsed");
                *arrivals.fall = Some(StructureFell {
                    cut,
                    toward,
                    seed,
                    cells: Vec::new(),
                });
            }
            // The changes that follow put them where they landed: this says how to draw it.
            WorldToClient::ColumnsFell { columns } => {
                debug!(columns = columns.as_slice().len(), "blocks came down");
                if chunks.draws() {
                    let columns = columns.as_slice();
                    chunks.drops.open(columns, &arrivals.world, &falling);
                }
            }
            // The changes that follow move them (ADR 0057): this says how to draw it.
            WorldToClient::BlocksPushed { push } => {
                debug!(mover = ?push.mover, "blocks pushed");
                if !arrivals.registry.contains(push.out) {
                    arrivals.unknown_block = Some(push.out);
                } else if chunks.draws() {
                    chunks.drops.push(&push, &arrivals.world, &falling);
                }
            }
            WorldToClient::EditAck { seq, result } => arrivals.edit_ack(seq, result),
            WorldToClient::ViewDistance { chunks } => {
                // Its unloads came first (same ordered channel); the fog follows it.
                granted.set_if_neq(GrantedViewDistance(Some(chunks)));
                debug!(chunks, "view distance granted by the server");
            }
            // The hour follows it from there (`crate::skies`).
            WorldToClient::DayTime(time) => {
                commands.queue(move |world: &mut World| crate::skies::hour::tell(world, time));
            }
            WorldToClient::Weather(now) => {
                commands.queue(move |world: &mut World| {
                    if let Some(mut weather) =
                        world.get_resource_mut::<crate::skies::weather::SkyWeather>()
                    {
                        crate::skies::weather::tell(&mut weather, now);
                    }
                });
            }
            WorldToClient::Particles(started) => {
                commands.queue(move |world: &mut World| {
                    if let Some(mut told) = world.get_resource_mut::<ParticlesTold>() {
                        told.add(started);
                    }
                });
            }
            WorldToClient::Sound(started) => {
                commands.queue(move |world: &mut World| {
                    if let Some(mut told) = world.get_resource_mut::<SoundsTold>() {
                        told.add(started);
                    }
                });
            }
            WorldToClient::ItemBroke(broke) => {
                commands.queue(move |world: &mut World| {
                    if let Some(mut told) = world.get_resource_mut::<BreaksTold>() {
                        told.add(broke);
                    }
                });
            }
            // What a press of the break button is for depends on it (`player::control::striking`).
            WorldToClient::PlayersHarmPlayers(harm) => {
                commands.queue(move |world: &mut World| {
                    if let Some(mut told) = world.get_resource_mut::<PlayersHarmPlayers>() {
                        told.0 = harm;
                    }
                });
            }
            WorldToClient::Notice { text, seconds } => {
                commands.queue(move |world: &mut World| {
                    let now = world.get_resource::<Time>().map(Time::elapsed);
                    if let Some(mut said) = world.get_resource_mut::<crate::session::ModNotices>() {
                        said.add(text.as_str(), seconds, now.unwrap_or_default());
                    }
                });
            }
            WorldToClient::EmotesOffered { emotes } => {
                commands.queue(move |world: &mut World| {
                    if let Some(mut offered) =
                        world.get_resource_mut::<super::emotes::OfferedEmotes>()
                    {
                        offered.0 = Some(emotes.as_slice().to_vec());
                    }
                });
            }
            WorldToClient::Gauges(now) => {
                commands.queue(move |world: &mut World| {
                    if let Some(mut told) = world.get_resource_mut::<crate::session::ToldGauges>() {
                        told.0 = Some(now);
                    }
                });
            }
            WorldToClient::Died { words } => {
                commands.queue(move |world: &mut World| {
                    if let Some(mut died) = world.get_resource_mut::<crate::session::Died>() {
                        died.0 = words.map(|words| words.as_str().to_owned());
                    }
                });
            }
            WorldToClient::Lying { events } => {
                commands.queue(move |world: &mut World| {
                    if let Some(mut told) = world.get_resource_mut::<LyingTold>() {
                        told.0.extend_from_slice(events.as_slice());
                    }
                });
            }
            WorldToClient::SavesStopped => {
                // Once a session, however often a hostile host says it.
                commands.queue(|world: &mut World| {
                    if !world.contains_resource::<crate::session::SavesStopped>() {
                        warn!("the server can no longer save this world");
                        world.insert_resource(crate::session::SavesStopped);
                    }
                });
            }
            // Shown by the console, matched to its request by id (`crate::console`).
            WorldToClient::CommandReply {
                request_id,
                outcome,
            } => {
                replies.write(CommandReplied {
                    request_id,
                    outcome,
                });
            }
            // Kept by the console for completion.
            WorldToClient::CommandNames { first, names } => {
                command_names.write(CommandNamesArrived {
                    first,
                    names: names
                        .as_slice()
                        .iter()
                        .map(|name| name.as_str().to_owned())
                        .collect(),
                });
            }
        }
        if let Some(block) = arrivals.unknown_block {
            invalid_from = Some((link, block));
            break;
        }
        if arrivals.too_much {
            too_much_from = Some(link);
            break;
        }
    }
    if let Some((link, block)) = invalid_from {
        // Nothing more from this server is applied: the connection ends.
        error!(
            ?block,
            "the server sent a block id outside its registry: disconnecting"
        );
        let why = "mossholm.lost.bad_world";
        inbox.queue.refuse(link, why, &mut commands);
    }
    if let Some(link) = too_much_from {
        error!(
            chunks = arrivals.revisions.held.len(),
            unloads = arrivals.unloads.len(),
            bytes = arrivals.revisions.bytes,
            light_bytes = terrain_light.heap_bytes(),
            view_distance = ?granted.0,
            "the server leaves more chunks with this game than its view distance holds, or than \
             max_world_mib allows: disconnecting"
        );
        inbox.queue.refuse(link, TOO_MUCH_WORLD, &mut commands);
    }
    if inbox.queue.messages.is_empty() {
        arrivals.close_fall();
    }
    for fall in arrivals.fell.drain(..) {
        fell.write(fall);
    }
    // Ends the borrows of `arrivals`: the unloads below need the whole `chunks`.
    let Arrivals {
        remesh,
        mut remesh_later,
        loaded,
        changed,
        dropped,
        gaps,
        ..
    } = arrivals;
    let mut unloaded = 0_usize;
    // The deferred unloads: a few per frame, in `ChunkPos` order.
    while pacing.allows_unload(unloaded, started.elapsed()) {
        let Some(pos) = inbox.unloads.pop_first() else {
            break;
        };
        // Its light leaves on the light thread, from the blocks it holds (ADR 0042).
        light.remove_chunk(&mut world, pos);
        revisions.forget(pos);
        biomes.forget(pos);
        above.forget(pos);
        predicted.chunk_replaced(pos);
        if let Some(trace) = trace.as_mut() {
            trace.chunk_replaced(pos);
        }
        chunks.unload(pos);
        unloaded += 1;
    }
    for (link, count) in acks {
        if let Ok((_, _, Some(mut sender))) = links.get_mut(link) {
            for count in chunk_acks(count) {
                sender.send::<IntentChannel>(ClientIntent::ChunkAck { count });
            }
        }
    }
    // The player's own edits put back, together: one parallel remesh, shown at once, then again
    // with their light once it lands (`terrain::light::apply_light_results`). In this frame too,
    // the blocks whose copies leave (`terrain::fall::columns`: a bounded number of chunks). The
    // server's other changes, however many: off the frame.
    let leaving = chunks.drops.leaving();
    light.show_copies(leaving.iter().copied());
    remesh_later.forget_within(&(&remesh | leaving));
    light.show_now(remesh);
    light.show_together(remesh_later);
    // One line per frame, not per message: a faulty server cannot flood the log.
    if gaps > 0 {
        warn!(
            gaps,
            "missed chunk revisions: chunks marked stale (details at debug level)"
        );
    }
    if dropped > 0 {
        warn!(
            dropped,
            "invalid world messages from the server dropped (details at debug level)"
        );
    }
    if loaded + unloaded + changed > 0 {
        debug!(
            loaded,
            unloaded,
            changed,
            waiting = inbox.queue.messages.len(),
            pending_unloads = inbox.unloads.len(),
            "world messages applied"
        );
    }
}

/// Ends the predicted edits the server has left unanswered for
/// `ConnectionSettings::edit_answer_timeout_ms` (it drops requests past its cap per frame): the
/// server's contents are shown again, as after a refusal. The wait counts the frames' time
/// ([`waited`](super::silence::waited)), and an answer
/// already received is never late: while one waits in the [`WorldInbox`], nothing ends here.
pub(crate) fn settle_unanswered_edits(
    time: Res<'_, Time<Real>>,
    settings: Res<'_, ConnectionSettings>,
    inbox: Res<'_, WorldInbox>,
    mut predicted: ResMut<'_, PredictedEdits>,
    mut world: ResMut<'_, VoxelWorld>,
    mut light: ResMut<'_, LightWorker>,
    trace: Option<ResMut<'_, EditTrace>>,
) {
    if !predicted.is_waiting() {
        return;
    }
    predicted.wait(super::silence::waited(&time));
    let longest = Duration::from_millis(settings.edit_answer_timeout_ms);
    let Some(seq) = predicted.overdue(longest) else {
        return;
    };
    if inbox.holds_an_ack() {
        return;
    }
    debug!(seq, "edits the server never answered are undone");
    if let Some(mut trace) = trace {
        trace.given_up(seq);
    }
    let ended = predicted.acknowledge(seq, None);
    let remesh = put_back(&mut world.reborrow(), &mut light, ended);
    light.show_now(remesh);
}

#[cfg(test)]
mod tests;
