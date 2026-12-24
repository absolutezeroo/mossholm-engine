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

use crate::terrain::light::LightWorker;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::time::Instant;

use bevy::prelude::*;
use game_net::IntentChannel;
use game_protocol::{
    ChangedCell, ChunkPayload, ClientIntent, CommandOutcome, EditResult, SkyMask, WorldToClient,
};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{
    BlockFlags, BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkRevision, ChunkStorage,
    DecodeError, FluidLayerError, LocalPos, check_fluid_layers,
};
use lightyear::prelude::client::Disconnect;
use lightyear::prelude::{MessageReceiver, MessageSender};

use crate::console::{CommandNamesArrived, CommandReplied};
use crate::net::edit_trace::EditTrace;
use crate::net::edits::{Contents, PredictedEdits};
use crate::net::view_distance::GrantedViewDistance;

use crate::terrain::chunks::ChunkMeshes;
use crate::terrain::fall::columns::DropContext;
use crate::terrain::fall::{FALL_REACH, MAX_FALL_CELLS, StructureFell};
use crate::terrain::meshing::{ArrivalPacing, MeshingSettings, Together};

pub fn plugin(app: &mut App) {
    // Every frame: lightyear drops unread messages in `Last`.
    app.init_resource::<ChunkRevisions>()
        .init_resource::<PredictedEdits>()
        .init_resource::<WorldInbox>()
        // Command replies, for the console (read only by the windowed client's).
        .add_message::<CommandReplied>()
        .add_message::<CommandNamesArrived>()
        // Not before the handshake installs the registry (step N8-5).
        .add_systems(
            Update,
            apply_world_messages
                .run_if(resource_exists::<Blocks>)
                .in_set(crate::schedule::ClientSet::Receive),
        );
}

/// A `ChunkData` the client refuses to store.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ChunkError {
    #[error("chunk outside the world bounds")]
    OutOfWorld,
    #[error("invalid encoded chunk: {0}")]
    Decode(#[from] DecodeError),
    #[error("block id {} is not in the client's registry", .0.0)]
    UnknownBlock(BlockId),
    /// A cell of the chunk and its second layer make no cell (`BlockRegistry::is_normal_cell`,
    /// step M4).
    #[error("a cell holds two parts that make no cell")]
    InvalidCell,
    /// Its layers break the fluid rules (ADR 0047).
    #[error(transparent)]
    Fluids(#[from] FluidLayerError),
}

/// A chunk as received: its blocks, its second layer when it holds mixed cells, and its fluid
/// layer when a cell holds a fluid (ADR 0047).
#[derive(Debug)]
pub struct ReceivedChunk {
    pub blocks: ChunkStorage,
    pub parts: Option<ChunkStorage>,
    pub fluids: Option<ChunkStorage>,
}

/// [`decode_chunk`] for a chunk and its optional layers, `[parts, fluids]` (step M4, ADR 0036
/// amendment; ADR 0047): all decoded and checked the same way, then every cell with a second
/// part must be a cell in its one form, and the layers must keep the fluid rules
/// (`check_fluid_layers`); a layer of air only is no layer. The cells are walked only when a
/// second layer came (a chunk holding mixed cells: rare), or a fluid one beside blocks some of
/// which hold no fluid.
pub fn decode_cells(
    pos: ChunkPos,
    payload: &ChunkPayload,
    layers: [Option<&ChunkPayload>; 2],
    registry: &BlockRegistry,
) -> Result<ReceivedChunk, ChunkError> {
    let blocks = decode_chunk(pos, payload, registry)?;
    let layer = |payload: Option<&ChunkPayload>| {
        let layer = payload.map(|payload| decode_chunk(pos, payload, registry));
        layer.transpose().map(|layer| {
            layer.filter(|layer| !matches!(layer, ChunkStorage::Uniform(BlockId::AIR)))
        })
    };
    let [parts, fluids] = layers.map(layer);
    let (parts, fluids) = (parts?, fluids?);
    if let Some(parts) = &parts {
        let invalid = LocalPos::all().any(|local| {
            let second = parts.get(local);
            second != BlockId::AIR
                && !registry.is_normal_cell(Cell {
                    first: blocks.get(local),
                    second,
                })
        });
        if invalid {
            return Err(ChunkError::InvalidCell);
        }
    }
    check_fluid_layers(registry, &blocks, parts.as_ref(), fluids.as_ref())?;
    Ok(ReceivedChunk {
        blocks,
        parts,
        fluids,
    })
}

/// Checks and decodes the content of chunk `pos`: inside the world, a valid encoding (zstd
/// decompression bounded to `MAX_ENCODED_CHUNK_LEN`, then `ChunkStorage::decode` validates it,
/// both in `ChunkStorage::decode_compressed`), and only blocks `registry` defines. The ids are
/// checked on the palette (at most 256 entries, unused ones included: stricter than the
/// voxels), never on the 32,768 voxels, except for a direct chunk (over 256 distinct blocks).
pub fn decode_chunk(
    pos: ChunkPos,
    payload: &ChunkPayload,
    registry: &BlockRegistry,
) -> Result<ChunkStorage, ChunkError> {
    if !pos.is_in_world() {
        return Err(ChunkError::OutOfWorld);
    }
    let known = |block: BlockId| registry.contains(block);
    match payload {
        ChunkPayload::Uniform(block) if known(*block) => Ok(ChunkStorage::Uniform(*block)),
        ChunkPayload::Uniform(block) => Err(ChunkError::UnknownBlock(*block)),
        ChunkPayload::Encoded(bytes) => {
            let chunk = ChunkStorage::decode_compressed(bytes.as_bytes())?;
            let unknown = match chunk.palette() {
                Some(palette) => palette.iter().copied().find(|&b| !known(b)),
                None => LocalPos::all().map(|l| chunk.get(l)).find(|&b| !known(b)),
            };
            match unknown {
                Some(block) => Err(ChunkError::UnknownBlock(block)),
                None => Ok(chunk),
            }
        }
    }
}

/// World messages received and not applied yet, and chunk unloads not done yet.
///
/// Messages are applied strictly in arrival order (the `World` channel is ordered: a
/// `BlockChanged` or an `EditAck` always comes after the chunk it touches), stopping between
/// two messages only. A `ChunkData` is acknowledged when it is applied, valid or not, so
/// every one is acknowledged exactly once whatever the queueing, and the server's in-flight
/// window then also bounds what waits here.
///
/// A `ChunkUnload` only records its chunk in `unloads`; at most
/// `MeshingSettings::max_unloads_per_frame` of them are done per frame (at least
/// `min_arrivals_per_frame`, more while the arrival budget lasts). The rule that keeps this
/// correct: the server unloads only chunks outside its retained cylinder (`R + 2`), beyond
/// the drawn region and the fog, never where the player can see, collide or aim; and a later
/// `ChunkData` of the same chunk (newer, the channel being ordered) cancels its pending
/// unload before it is stored. Until done, the chunk only stays in memory and on screen
/// behind the fog a few frames longer.
///
/// A server that keeps to the window never fills `MeshingSettings::max_inbox_mib`; past it the
/// client disconnects itself (audit A40: a hostile host could take all of a guest's memory).
#[derive(Resource, Default, Debug)]
pub struct WorldInbox {
    /// Messages in arrival order.
    queue: Waiting,
    /// Chunks the server unloaded, not removed yet: held ones only, so no more than those.
    unloads: BTreeSet<ChunkPos>,
    /// The structure falling now (ADR 0045, stage X2): opened by a `StructureCollapsed`, the
    /// cells the `BlocksChanged` after it remove copied as they were, closed by any other
    /// message or an empty inbox (its changes may span frames under the arrival budget).
    fall: Option<StructureFell>,
}

/// The messages waiting, each with the link (entity) it came from (for its ack), and the bytes
/// they take in memory.
#[derive(Default, Debug)]
struct Waiting {
    messages: VecDeque<(Entity, WorldToClient)>,
    bytes: usize,
}

impl Waiting {
    fn push(&mut self, link: Entity, message: WorldToClient) {
        self.bytes += memory_of(&message);
        self.messages.push_back((link, message));
    }

    fn pop(&mut self) -> Option<(Entity, WorldToClient)> {
        let (link, message) = self.messages.pop_front()?;
        self.bytes -= memory_of(&message);
        Some((link, message))
    }

    /// Ends the connection to `link` for what its server sent, telling the player `why`:
    /// nothing more of it is applied.
    fn refuse(&mut self, link: Entity, why: &str, commands: &mut Commands<'_, '_>) {
        *self = Self::default();
        crate::session::notify(commands, why.to_owned());
        commands.trigger(Disconnect { entity: link });
    }
}

/// The bytes a waiting message takes in memory, what it points to included.
fn memory_of(message: &WorldToClient) -> usize {
    let chunk = |payload: &ChunkPayload| match payload {
        ChunkPayload::Uniform(_) => 0,
        ChunkPayload::Encoded(bytes) => bytes.as_bytes().len(),
    };
    let pointed = match message {
        WorldToClient::ChunkData {
            payload,
            parts,
            fluids,
            ..
        } => chunk(payload) + parts.as_ref().map_or(0, chunk) + fluids.as_ref().map_or(0, chunk),
        WorldToClient::BlocksChanged { cells, .. } | WorldToClient::FluidsChanged { cells, .. } => {
            size_of_val(cells.as_slice())
        }
        WorldToClient::CommandReply {
            outcome: CommandOutcome::Done(text),
            ..
        } => {
            let args = text.args.as_slice();
            let texts: usize = args.iter().map(|arg| arg.as_str().len()).sum();
            text.key.as_str().len() + size_of_val(args) + texts
        }
        WorldToClient::CommandNames { names, .. } => {
            let names = names.as_slice();
            let texts: usize = names.iter().map(|name| name.as_str().len()).sum();
            size_of_val(names) + texts
        }
        WorldToClient::ColumnsFell { columns } => size_of_val(columns.as_slice()),
        WorldToClient::BlocksPushed { push } => size_of_val(push.cells.as_slice()),
        // At most a short name.
        WorldToClient::CommandReply { .. }
        | WorldToClient::ChunkUnload { .. }
        | WorldToClient::BlockChanged { .. }
        | WorldToClient::EditAck { .. }
        | WorldToClient::ViewDistance { .. }
        | WorldToClient::CellChanged { .. }
        | WorldToClient::SkyChanged { .. }
        | WorldToClient::StructureCollapsed { .. }
        | WorldToClient::SavesStopped => 0,
    };
    size_of::<(Entity, WorldToClient)>() + pointed
}

impl WorldInbox {
    /// Unloads received and not done yet.
    #[cfg(test)]
    pub fn pending_unloads(&self) -> usize {
        self.unloads.len()
    }
}

/// The revision of every chunk the client holds, and the chunks known to have missed a
/// change. A `BlockChanged` must carry the held revision + 1: the single ordered `World`
/// channel makes a gap a server bug, never reordering.
#[derive(Resource, Default, Debug)]
pub struct ChunkRevisions {
    held: HashMap<ChunkPos, ChunkRevision>,
    /// Chunks that skipped a revision: their content may be wrong until the server sends them
    /// again. The client never asks for a chunk (INV-18).
    // ponytail: only logged and recorded; nothing resends the chunk yet. ADR 0014 wants a
    // disconnection (reconnect = clean reload); step S2 can resend instead.
    stale: HashSet<ChunkPos>,
}

impl ChunkRevisions {
    /// The chunks marked stale (tests).
    #[cfg(test)]
    pub(crate) fn stale(&self) -> &HashSet<ChunkPos> {
        &self.stale
    }

    /// The revision held of chunk `pos`, if it is held.
    pub fn get(&self, pos: ChunkPos) -> Option<ChunkRevision> {
        self.held.get(&pos).copied()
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

/// Applies the server's world messages in order, under the frame's arrival budget (the rest
/// waits in the [`WorldInbox`]): a valid chunk replaces the client's copy (and the
/// predictions in it), cancels a pending unload of it and is queued for meshing with its
/// neighbours once its light is published (`terrain::light`); an invalid one is logged and dropped; an unload is recorded, then done a few per
/// frame. A block id outside the registry (the server's, step N8-6b), in a chunk, a block
/// change or an edit refusal, is invalid server data: applying stops at that message, the
/// rest of the inbox is dropped and the client disconnects itself. A block change is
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
    mut world: ResMut<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    mut revisions: ResMut<'_, ChunkRevisions>,
    mut predicted: ResMut<'_, PredictedEdits>,
    mut granted: ResMut<'_, GrantedViewDistance>,
    mut replies: MessageWriter<'_, CommandReplied>,
    mut command_names: MessageWriter<'_, CommandNamesArrived>,
    mut chunks: ChunkMeshes<'_, '_>,
    mut light: ResMut<'_, LightWorker>,
    mut commands: Commands<'_, '_>,
    mut trace: Option<ResMut<'_, EditTrace>>,
    mut fell: MessageWriter<'_, StructureFell>,
    falling: DropContext<'_>,
) {
    for (link, mut receiver, _) in &mut links {
        for message in receiver.receive() {
            inbox.queue.push(link, message);
        }
    }
    if inbox.queue.bytes > settings.max_inbox_bytes()
        && let Some(&(link, _)) = inbox.queue.messages.back()
    {
        error!(
            waiting = inbox.queue.messages.len(),
            bytes = inbox.queue.bytes,
            "the server sends far more than its window allows: disconnecting"
        );
        let why = "the server sent more world data than a game can hold";
        inbox.queue.refuse(link, why, &mut commands);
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
        unknown_block: None,
    };
    let mut invalid_from = None;
    let pacing = ArrivalPacing::new(&settings);
    let started = Instant::now();
    let mut applied = 0;
    while pacing.light_allows(arrivals.light.backlog()) && pacing.allows(applied, started.elapsed())
    {
        let Some((link, message)) = inbox.queue.pop() else {
            break;
        };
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
            } => {
                match acks.iter_mut().find(|(l, _)| *l == link) {
                    Some((_, count)) => *count += 1,
                    None => acks.push((link, 1)),
                }
                let layers = [parts.as_ref(), fluids.as_ref()];
                arrivals.chunk_data(pos, revision, &payload, layers, sky);
            }
            // ADR 0042 step L5: the columns the sky reaches above a held chunk changed.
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
            // ADR 0045: the changes that follow remove what fell; the fall's animation is
            // stage X2's.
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
            WorldToClient::SavesStopped => {
                warn!("the server can no longer save this world");
                commands.insert_resource(crate::session::SavesStopped);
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
            // Kept by the console for completion (step D5-10).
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
    }
    if let Some((link, block)) = invalid_from {
        // Nothing more from this server is applied: the connection ends.
        error!(
            ?block,
            "the server sent a block id outside its registry: disconnecting"
        );
        let why = "the server sent invalid world data";
        inbox.queue.refuse(link, why, &mut commands);
    }
    if inbox.queue.messages.is_empty() {
        arrivals.close_fall();
    }
    for fall in arrivals.fell.drain(..) {
        fell.write(fall);
    }
    // Ends the borrows of `arrivals`: the unloads below need the whole `chunks`.
    let Arrivals {
        mut remesh,
        mut remesh_later,
        loaded,
        changed,
        dropped,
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
        revisions.held.remove(&pos);
        revisions.stale.remove(&pos);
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
    // with their light once it lands (`terrain::light::apply_light_results`). With them the
    // blocks whose copies leave in this frame (`terrain::fall::columns`: a bounded number of
    // chunks). The server's other changes, however many: off the frame.
    remesh.extend(chunks.drops.leaving());
    remesh_later.forget_within(&remesh);
    light.show_now(remesh);
    light.show_together(remesh_later);
    // One line per frame, not per message: a faulty server cannot flood the log.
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

/// What one frame's world messages change (see [`apply_world_messages`]), and what they leave
/// for the end of the frame: the chunks to remesh, and the counts the log reports. One method
/// per message that touches the world, with every check it had. The resources a message may
/// not touch are `Mut` reborrows, so they are marked changed only when written, as before.
struct Arrivals<'a> {
    world: Mut<'a, VoxelWorld>,
    registry: &'a BlockRegistry,
    revisions: &'a mut ChunkRevisions,
    predicted: Mut<'a, PredictedEdits>,
    /// The block inspector's edits (audit D12 O02-b), told each answer and replaced chunk.
    trace: Option<Mut<'a, EditTrace>>,
    /// The inbox's pending unloads ([`WorldInbox`]).
    unloads: &'a mut BTreeSet<ChunkPos>,
    /// The inbox's open fall ([`WorldInbox::fall`]), and the falls closed this frame.
    fall: &'a mut Option<StructureFell>,
    fell: Vec<StructureFell>,
    /// Every write of the world goes through it, so the light follows (ADR 0042).
    light: &'a mut LightWorker,
    /// Chunks an edit ack touched: remeshed together at the end.
    remesh: BTreeSet<ChunkPos>,
    /// Chunks the server's changes touched: meshed off the frame, each set shown together.
    remesh_later: Together,
    /// The most chunks of such a set (`MeshingSettings::max_shown_together`).
    most_together: usize,
    loaded: usize,
    changed: usize,
    dropped: usize,
    /// A block id outside the installed registry, in a chunk or a block change: invalid server
    /// data (ADR 0012, decision D11), which ends the connection.
    unknown_block: Option<BlockId>,
}

/// The layer of a chunk many changes write ([`Arrivals::cells_changed`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Layer {
    Blocks,
    Fluids,
}

impl Arrivals<'_> {
    /// A chunk from the server (already counted for its ack): if valid, it cancels a pending
    /// unload of it, replaces the client's copy and the predictions in it and is queued for
    /// meshing with its neighbours; a block id outside the registry ends the connection
    /// ([`Self::unknown_block`]); any other invalid one is logged and dropped (the area stays
    /// as it was: an unload pending for it still happens).
    fn chunk_data(
        &mut self,
        pos: ChunkPos,
        revision: ChunkRevision,
        payload: &ChunkPayload,
        layers: [Option<&ChunkPayload>; 2],
        sky: SkyMask,
    ) {
        match decode_cells(pos, payload, layers, self.registry) {
            Ok(chunk) => {
                // Newer than any unload of it received before (ordered channel).
                self.unloads.remove(&pos);
                // Stored, and its light computed on the light thread: the chunk is queued
                // for meshing once that light is published (`LightWorker::exchange`). The
                // same blocks again only change the sky (a roof built or broken far above).
                self.light.store_chunk(
                    &mut self.world,
                    pos,
                    chunk.blocks,
                    chunk.parts,
                    chunk.fluids,
                    sky.columns(),
                );
                self.revisions.held.insert(pos, revision);
                self.revisions.stale.remove(&pos);
                self.predicted.chunk_replaced(pos);
                if let Some(trace) = self.trace.as_mut() {
                    trace.chunk_replaced(pos);
                }
                self.loaded += 1;
            }
            Err(ChunkError::UnknownBlock(block)) => {
                self.unknown_block = Some(block);
            }
            Err(error) => {
                debug!(?pos, %error, "chunk from the server dropped");
                self.dropped += 1;
            }
        }
    }

    /// The open mask of chunk `pos` is now `sky` (ADR 0042 step L5): its stack top re-seeded
    /// when it is held; the meshes whose light changed are rebuilt with the frame's others.
    fn sky_changed(&mut self, pos: ChunkPos, sky: SkyMask) {
        self.light.set_sky(pos, sky.columns());
    }

    /// Whether a change bringing `chunk` to `revision` is to be applied: the chunk is held and
    /// the revision newer than the held one (a gap is applied, the chunk marked stale).
    fn is_news(&mut self, chunk: ChunkPos, revision: ChunkRevision) -> bool {
        let Some(&held) = self.revisions.held.get(&chunk) else {
            // Never sent by a correct server: it only sends changes of held chunks.
            debug!(?chunk, "change in a chunk the client does not hold");
            self.dropped += 1;
            return false;
        };
        match RevisionCheck::of(held, revision) {
            RevisionCheck::Old => {
                debug!(?chunk, ?revision, ?held, "old change ignored");
                return false;
            }
            RevisionCheck::Gap => {
                warn!(
                    ?chunk,
                    ?revision,
                    ?held,
                    "missed chunk revisions: chunk marked stale"
                );
                self.revisions.stale.insert(chunk);
            }
            RevisionCheck::Next => {}
        }
        true
    }

    /// The server's contents of `pos`, under a prediction or as shown; `None` outside the held
    /// chunks.
    fn server_contents(&self, pos: BlockPos) -> Option<Contents> {
        self.predicted.server_contents(pos).or_else(|| {
            Some(Contents {
                cell: self.world.cell(pos)?,
                fluid: self.world.fluid(pos)?,
            })
        })
    }

    /// `pos` holds `contents` on the server, at `revision` of its chunk: shown unless a
    /// predicted edit covers the cell.
    fn apply_change(&mut self, pos: BlockPos, contents: Contents, revision: ChunkRevision) {
        self.revisions.held.insert(pos.chunk(), revision);
        if self.predicted.server_changed(pos, contents) {
            self.write(pos, contents);
            self.remesh_later
                .join(pos.chunks_to_remesh(), self.most_together);
        }
        self.changed += 1;
    }

    /// A change that cannot be written: dropped, its chunk marked stale.
    fn refuse_change(&mut self, pos: BlockPos) {
        self.revisions.stale.insert(pos.chunk());
        self.dropped += 1;
    }

    /// A cell change (`BlockChanged`, a single block; `CellChanged`, two parts, step M4):
    /// checked against the held revision ([`Self::is_news`]), then against the registry (an
    /// unknown id is never written and ends the connection; two parts making no cell are
    /// dropped and the chunk marked stale), then applied. The cell's fluid stays or is
    /// displaced by the rule the server applied (ADR 0047): it sends no message for it.
    fn cell_changed(&mut self, pos: BlockPos, cell: Cell, revision: ChunkRevision) {
        if !self.is_news(pos.chunk(), revision) {
            return;
        }
        if let Some(unknown) = [cell.first, cell.second]
            .into_iter()
            .find(|&block| !self.registry.contains(block))
        {
            // The registry is the server's (step N8-6): an id outside it is invalid server
            // data, never written (INV-16), and ends the connection.
            self.unknown_block = Some(unknown);
            return;
        }
        let registry = self.registry;
        let Some(old) = self.server_contents(pos) else {
            self.refuse_change(pos);
            return;
        };
        if !is_blocks_cell(registry, cell) {
            debug!(?pos, ?cell, "cell change with parts that make no cell");
            self.refuse_change(pos);
            return;
        }
        self.apply_change(pos, old.with_cell(cell, registry), revision);
    }

    /// The fluid of `pos` is now `fluid` (`FluidsChanged`, ADR 0047), checked as a cell change;
    /// a block that is no fluid, or a fluid in a cell that holds none, is dropped and the
    /// chunk marked stale.
    fn fluid_changed(&mut self, pos: BlockPos, fluid: BlockId, revision: ChunkRevision) {
        if !self.is_news(pos.chunk(), revision) {
            return;
        }
        if !self.registry.contains(fluid) {
            self.unknown_block = Some(fluid);
            return;
        }
        match self.server_contents(pos) {
            Some(old) if self.registry.fits_fluid(old.cell, fluid) => {
                self.apply_change(pos, Contents { fluid, ..old }, revision);
            }
            _ => {
                debug!(?pos, ?fluid, "fluid change the cell cannot hold");
                self.refuse_change(pos);
            }
        }
    }

    /// Ends the open fall, if any: sent at the end of the frame when it copied a cell.
    fn close_fall(&mut self) {
        if let Some(fall) = self.fall.take()
            && !fall.cells.is_empty()
        {
            self.fell.push(fall);
        }
    }

    /// Many cells of `chunk` changed at once (ADR 0045's collapse, ADR 0047's flow), in one of
    /// its layers: each applied as the `BlockChanged` (or the fluid change) it stands for, at its own revision (`revision` is the last), with every
    /// check of [`Self::cell_changed`] or [`Self::fluid_changed`]. A cell outside the chunk, or a revision that cannot
    /// hold the count, is invalid: the rest of the message is dropped and the chunk marked
    /// stale.
    fn cells_changed(
        &mut self,
        chunk: ChunkPos,
        revision: ChunkRevision,
        cells: &[ChangedCell],
        layer: Layer,
    ) {
        let first = cells
            .len()
            .checked_sub(1)
            .and_then(|back| u32::try_from(back).ok())
            .and_then(|back| revision.0.checked_sub(back));
        let Some(first) = first else {
            if self.revisions.held.contains_key(&chunk) {
                self.revisions.stale.insert(chunk);
            }
            debug!(
                ?chunk,
                ?revision,
                cells = cells.len(),
                "block changes that cannot be applied"
            );
            self.dropped += 1;
            return;
        };
        for (offset, changed) in (0_u32..).zip(cells) {
            let Some(local) = LocalPos::from_index(changed.index) else {
                debug!(
                    ?chunk,
                    index = changed.index,
                    "block change outside its chunk"
                );
                self.revisions.stale.insert(chunk);
                self.dropped += 1;
                return;
            };
            let pos = chunk.block(local);
            // The open fall's copy of what goes (stage X2), as it was before the change.
            if layer == Layer::Blocks
                && changed.block == BlockId::AIR
                && let Some(fall) = self.fall.as_mut()
                && fall.cells.len() < MAX_FALL_CELLS
                && [pos.x - fall.cut.x, pos.y - fall.cut.y, pos.z - fall.cut.z]
                    .iter()
                    .all(|d| d.abs() <= FALL_REACH)
                && let Some(old) = self.world.cell(pos)
                && old.first != BlockId::AIR
            {
                fall.cells.push((pos, old));
            }
            let revision = ChunkRevision(first.saturating_add(offset));
            match layer {
                Layer::Blocks => self.cell_changed(pos, Cell::single(changed.block), revision),
                Layer::Fluids => self.fluid_changed(pos, changed.block, revision),
            }
            if self.unknown_block.is_some() {
                return;
            }
        }
    }

    /// An edit ack: ends the predictions of `seq` and puts back the server's block where none
    /// is left. A refusal naming a block outside the registry ([`trusted_ack`]) is invalid
    /// server data, like an unknown id in a chunk: nothing of it is used, and the connection
    /// ends ([`Self::unknown_block`]).
    fn edit_ack(&mut self, seq: u32, result: EditResult) {
        let result = match trusted_ack(result, self.registry.len()) {
            Ok(result) => result,
            Err(actual) => {
                debug!(
                    seq,
                    ?actual,
                    "edit refusal with a block outside the registry"
                );
                self.unknown_block = Some(actual);
                return;
            }
        };
        // The inspector records the answer as sent, a refusal's cell even when it is unusable.
        if let Some(trace) = self.trace.as_mut() {
            let answer = match result {
                EditResult::Accepted => None,
                EditResult::Rejected {
                    pos,
                    actual,
                    actual_second,
                    ..
                } => Some((
                    pos,
                    Cell {
                        first: actual,
                        second: actual_second,
                    },
                )),
            };
            trace.answered(seq, answer);
        }
        let refused = match result {
            EditResult::Accepted => None,
            EditResult::Rejected {
                pos,
                actual,
                actual_second,
                actual_fluid: fluid,
            } => {
                let cell = Cell {
                    first: actual,
                    second: actual_second,
                };
                debug!(seq, ?pos, ?cell, ?fluid, "edit rejected by the server");
                if is_blocks_cell(self.registry, cell) && self.registry.fits_fluid(cell, fluid) {
                    Some((pos, Contents { cell, fluid }))
                } else {
                    // Its cell is not used: the prediction ends on the cell remembered.
                    debug!(
                        ?pos,
                        ?cell,
                        ?fluid,
                        "edit refusal with contents no cell holds"
                    );
                    self.revisions.stale.insert(pos.chunk());
                    self.dropped += 1;
                    None
                }
            }
        };
        for (pos, contents) in self.predicted.acknowledge(seq, refused) {
            let shown = self.world.cell(pos).zip(self.world.fluid(pos));
            if shown.is_some_and(|shown| shown != (contents.cell, contents.fluid)) {
                self.write(pos, contents);
                self.remesh.extend(pos.chunks_to_remesh());
            }
        }
    }

    /// Writes `contents` at `pos`, its light following (ADR 0042); the caller remeshes what it
    /// touches.
    fn write(&mut self, pos: BlockPos, contents: Contents) {
        self.light
            .write(&mut self.world, pos, contents.cell, contents.fluid);
    }
}

/// The `ChunkAck` counts acknowledging `received` chunks: one ack, split only past
/// `u16::MAX` (never with the server's window of at most 256), none for zero.
fn chunk_acks(mut received: usize) -> impl Iterator<Item = u16> {
    std::iter::from_fn(move || {
        let count = u16::try_from(received).unwrap_or(u16::MAX);
        received -= usize::from(count);
        (count > 0).then_some(count)
    })
}

/// An edit ack as the client may use it: a refusal's `actual` block must be in the registry of
/// `block_count` ids (INV-16, as every block the server sends); else `Err` with that block,
/// invalid server data.
fn trusted_ack(result: EditResult, block_count: usize) -> Result<EditResult, BlockId> {
    match result {
        EditResult::Rejected {
            actual,
            actual_second,
            actual_fluid,
            ..
        } => match [actual, actual_second, actual_fluid]
            .into_iter()
            .find(|block| usize::from(block.0) >= block_count)
        {
            Some(unknown) => Err(unknown),
            None => Ok(result),
        },
        EditResult::Accepted => Ok(result),
    }
}

/// Whether the block layers may hold `cell`: parts in normal form, no fluid among them (it has
/// its own layer, ADR 0047).
fn is_blocks_cell(registry: &BlockRegistry, cell: Cell) -> bool {
    registry.is_normal_cell(cell)
        && ![cell.first, cell.second]
            .into_iter()
            .any(|part| registry.is(part, BlockFlags::LIQUID))
}

#[cfg(test)]
mod tests {
    use game_protocol::EncodedChunk;

    use super::*;

    fn registry() -> BlockRegistry {
        crate::content::load_shipped_registry().expect("shipped content loads")
    }

    const ORIGIN: ChunkPos = ChunkPos::new(0, 0, 0);

    #[test]
    fn a_refusal_with_an_unknown_block_is_not_trusted() {
        let pos = BlockPos::new(1, 2, 3);
        let known = EditResult::Rejected {
            pos,
            actual: BlockId(4),
            actual_second: BlockId(3),
            actual_fluid: BlockId(2),
        };
        assert_eq!(trusted_ack(known, 5), Ok(known));
        assert_eq!(
            trusted_ack(EditResult::Accepted, 0),
            Ok(EditResult::Accepted)
        );
        let unknown = EditResult::Rejected {
            pos,
            actual: BlockId(5),
            actual_second: BlockId::AIR,
            actual_fluid: BlockId::AIR,
        };
        assert_eq!(trusted_ack(unknown, 5), Err(BlockId(5)));
        // Step M4: the second part is checked too.
        let unknown_second = EditResult::Rejected {
            pos,
            actual: BlockId(4),
            actual_second: BlockId(9),
            actual_fluid: BlockId::AIR,
        };
        assert_eq!(trusted_ack(unknown_second, 5), Err(BlockId(9)));
        // Step W5: and the fluid.
        let unknown_fluid = EditResult::Rejected {
            pos,
            actual: BlockId(4),
            actual_second: BlockId::AIR,
            actual_fluid: BlockId(7),
        };
        assert_eq!(trusted_ack(unknown_fluid, 5), Err(BlockId(7)));
    }

    /// Step W5 (ADR 0047): a fluid layer is decoded and checked with the chunk: its ids known,
    /// fluids only, each in a cell that holds one, and no fluid among the blocks.
    #[test]
    fn a_fluid_layer_is_checked_with_its_chunk() {
        let registry = registry();
        let id = |name: &str| registry.id_of(name).unwrap();
        let stone = ChunkPayload::Uniform(id("mossholm_survival:stone"));
        let fluid = (0..registry.len())
            .filter_map(|raw| u16::try_from(raw).ok().map(BlockId))
            .find(|&id| registry.is(id, BlockFlags::LIQUID))
            .unwrap();
        let sea = ChunkPayload::Uniform(fluid);
        let air = ChunkPayload::Uniform(BlockId::AIR);
        let decode = |blocks, fluids| decode_cells(ORIGIN, blocks, [None, Some(fluids)], &registry);
        let received = decode(&air, &sea).unwrap();
        assert_eq!(received.fluids, Some(ChunkStorage::Uniform(fluid)));
        let refused = |blocks, fluids| decode(blocks, fluids).map(|_| ()).unwrap_err();
        assert_eq!(
            refused(&stone, &sea),
            ChunkError::Fluids(FluidLayerError::NotHeld)
        );
        assert_eq!(
            refused(&air, &stone),
            ChunkError::Fluids(FluidLayerError::NotAFluid)
        );
        assert_eq!(
            refused(&sea, &air),
            ChunkError::Fluids(FluidLayerError::FluidInBlockLayer)
        );
        let unknown = BlockId(u16::try_from(registry.len()).unwrap());
        assert_eq!(
            refused(&air, &ChunkPayload::Uniform(unknown)),
            ChunkError::UnknownBlock(unknown)
        );
    }

    #[test]
    fn chunk_acks_cover_the_count_once() {
        assert_eq!(chunk_acks(0).count(), 0);
        assert_eq!(chunk_acks(7).collect::<Vec<_>>(), [7]);
        let big: Vec<_> = chunk_acks(usize::from(u16::MAX) * 2 + 3).collect();
        assert_eq!(big, [u16::MAX, u16::MAX, 3]);
    }

    #[test]
    fn revisions_must_follow_each_other() {
        let check =
            |held, received| RevisionCheck::of(ChunkRevision(held), ChunkRevision(received));
        assert_eq!(check(0, 1), RevisionCheck::Next);
        assert_eq!(check(u32::MAX, 0), RevisionCheck::Next, "wraps");
        assert_eq!(check(5, 5), RevisionCheck::Old);
        assert_eq!(check(5, 4), RevisionCheck::Old);
        assert_eq!(
            check(1, u32::MAX),
            RevisionCheck::Old,
            "older across the wrap"
        );
        assert_eq!(check(5, 7), RevisionCheck::Gap);
        assert_eq!(check(u32::MAX, 3), RevisionCheck::Gap);
    }

    #[test]
    fn uniform_and_encoded_chunks_decode() {
        let registry = registry();
        let stone = registry.id_of("mossholm_survival:stone").unwrap();
        let uniform = decode_chunk(ORIGIN, &ChunkPayload::Uniform(stone), &registry);
        assert_eq!(uniform, Ok(ChunkStorage::Uniform(stone)));

        let mut chunk = ChunkStorage::default();
        chunk.set(LocalPos::new(1, 2, 3).unwrap(), stone);
        let bytes = EncodedChunk::try_from(chunk.encode_compressed().unwrap()).unwrap();
        let decoded = decode_chunk(ORIGIN, &ChunkPayload::Encoded(bytes), &registry);
        assert_eq!(decoded, Ok(chunk));
    }

    /// Step M4: a chunk with a second layer decodes when each of its pairs is a cell in its
    /// one form; a layer of air only is no layer; a pair making no cell refuses the chunk,
    /// and an unknown id in the layer is an unknown block.
    #[test]
    fn a_second_layer_is_checked_pair_by_pair() {
        let slab = "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, \
                    8, 16)]))])";
        let files: Vec<(&str, &str)> = game_content::test_support::GAME_BLOCK_FILES
            .iter()
            .copied()
            .chain([("test_oak_slab.ron", slab)])
            .collect();
        let registry = game_content::test_support::shipped_with(&files)
            .unwrap()
            .registry;
        let id = |key: &str| {
            registry
                .resolve_name(key)
                .and_then(|full| registry.id_of(&full))
                .unwrap()
        };
        let (stone, oak) = (
            id("mossholm_survival:cobblestone_slab[half_cell=bottom]"),
            id("mossholm_survival:test_oak_slab[half_cell=top]"),
        );
        let local = LocalPos::new(1, 2, 3).unwrap();
        let encoded = |chunk: &ChunkStorage| {
            ChunkPayload::Encoded(
                EncodedChunk::try_from(chunk.encode_compressed().unwrap()).unwrap(),
            )
        };
        let mut blocks = ChunkStorage::default();
        blocks.set(local, stone);
        let mut parts = ChunkStorage::default();
        parts.set(local, oak);
        let received = decode_cells(
            ORIGIN,
            &encoded(&blocks),
            [Some(&encoded(&parts)), None],
            &registry,
        )
        .unwrap();
        assert_eq!(received.parts.as_ref().map(|p| p.get(local)), Some(oak));
        let air = ChunkPayload::Uniform(BlockId::AIR);
        let received = decode_cells(
            ORIGIN,
            &encoded(&blocks),
            [Some(&air), Some(&air)],
            &registry,
        )
        .unwrap();
        assert!(received.parts.is_none(), "a layer of air is no layer");
        assert!(received.fluids.is_none(), "nor is a fluid one");
        // The oak half over air, and the stone half under a stone half: no cell.
        for (first, second) in [(BlockId::AIR, oak), (stone, stone)] {
            let mut blocks = ChunkStorage::default();
            blocks.set(local, first);
            let mut parts = ChunkStorage::default();
            parts.set(local, second);
            assert_eq!(
                decode_cells(
                    ORIGIN,
                    &encoded(&blocks),
                    [Some(&encoded(&parts)), None],
                    &registry,
                )
                .map(|_| ()),
                Err(ChunkError::InvalidCell)
            );
        }
        let unknown = BlockId(u16::try_from(registry.len()).unwrap());
        assert_eq!(
            decode_cells(
                ORIGIN,
                &encoded(&blocks),
                [Some(&ChunkPayload::Uniform(unknown)), None],
                &registry
            )
            .map(|_| ()),
            Err(ChunkError::UnknownBlock(unknown))
        );
    }

    #[test]
    fn invalid_chunks_are_refused() {
        let registry = registry();
        let air = ChunkPayload::Uniform(BlockId::AIR);
        let below = ChunkPos::new(0, -10_000, 0);
        assert_eq!(
            decode_chunk(below, &air, &registry),
            Err(ChunkError::OutOfWorld)
        );

        let garbage = ChunkPayload::Encoded(EncodedChunk::try_from(vec![0xFF; 7]).unwrap());
        assert!(matches!(
            decode_chunk(ORIGIN, &garbage, &registry),
            Err(ChunkError::Decode(_))
        ));

        let unknown = BlockId(u16::try_from(registry.len()).unwrap());
        assert_eq!(
            decode_chunk(ORIGIN, &ChunkPayload::Uniform(unknown), &registry),
            Err(ChunkError::UnknownBlock(unknown))
        );
        let mut chunk = ChunkStorage::default();
        chunk.set(LocalPos::new(31, 31, 31).unwrap(), unknown);
        let bytes = EncodedChunk::try_from(chunk.encode_compressed().unwrap()).unwrap();
        assert_eq!(
            decode_chunk(ORIGIN, &ChunkPayload::Encoded(bytes), &registry),
            Err(ChunkError::UnknownBlock(unknown))
        );
    }

    /// A direct chunk has no palette to check: its voxels are read, and one unknown id is
    /// enough to refuse it.
    #[test]
    fn direct_chunks_are_checked_voxel_by_voxel() {
        let registry = registry();
        let unknown = BlockId(u16::try_from(registry.len()).unwrap());
        let voxels = vec![BlockId::AIR; game_voxel::CHUNK_VOLUME].into_boxed_slice();
        let mut chunk = ChunkStorage::Direct(voxels.try_into().unwrap());
        assert!(chunk.palette().is_none());
        let encoded = |chunk: &ChunkStorage| {
            ChunkPayload::Encoded(
                EncodedChunk::try_from(chunk.encode_compressed().unwrap()).unwrap(),
            )
        };
        assert!(decode_chunk(ORIGIN, &encoded(&chunk), &registry).is_ok());
        chunk.set(LocalPos::new(31, 31, 31).unwrap(), unknown);
        assert_eq!(
            decode_chunk(ORIGIN, &encoded(&chunk), &registry),
            Err(ChunkError::UnknownBlock(unknown))
        );
    }

    /// A fluid named as a block, by a change or by an edit's refusal, never enters the block
    /// layers.
    #[test]
    fn a_fluid_is_no_blocks_cell() {
        let registry = game_content::test_support::shipped_registry();
        let id = |name: &str| {
            let key = registry.resolve_name(name).unwrap();
            registry.id_of(&key).unwrap()
        };
        let (stone, water) = (id("mossholm_survival:stone"), id("mossholm_survival:water"));
        assert!(is_blocks_cell(&registry, Cell::single(stone)));
        assert!(is_blocks_cell(&registry, Cell::single(BlockId::AIR)));
        assert!(!is_blocks_cell(&registry, Cell::single(water)));
    }
}
