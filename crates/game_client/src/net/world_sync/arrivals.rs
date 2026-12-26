//! One message applied to the client's world: a chunk, a change, an edit's answer.

use std::collections::BTreeSet;

use bevy::prelude::*;
use game_protocol::{ChangedCell, ChunkBiomes, ChunkPayload, EditResult, SkyMask};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockFlags, BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkRevision, LocalPos,
};

use super::{ChunkError, ChunkRevisions, RevisionCheck, decode_cells};
use crate::net::edit_trace::EditTrace;
use crate::net::edits::{Contents, PredictedEdits};
use crate::skies::biomes::BiomeMaps;
use crate::skies::cover::SkyAbove;
use crate::terrain::fall::{FALL_REACH, MAX_FALL_CELLS, StructureFell};
use crate::terrain::light::LightWorker;
use crate::terrain::meshing::Together;

/// What one frame's world messages change (see
/// [`apply_world_messages`](super::apply_world_messages)), and what they leave for the end of the
/// frame: the chunks to remesh, and the counts the log reports. One method per message that touches
/// the world, with every check it had. The resources a message may not touch are `Mut` reborrows,
/// so they are marked changed only when written, as before.
pub(super) struct Arrivals<'a> {
    pub(super) world: Mut<'a, VoxelWorld>,
    pub(super) registry: &'a BlockRegistry,
    pub(super) revisions: &'a mut ChunkRevisions,
    /// The biomes of the columns held (ADR 0019).
    pub(super) biomes: &'a mut BiomeMaps,
    pub(super) above: &'a mut SkyAbove,
    pub(super) predicted: Mut<'a, PredictedEdits>,
    /// The block inspector's edits, told each answer and replaced chunk.
    pub(super) trace: Option<Mut<'a, EditTrace>>,
    /// The inbox's pending unloads ([`WorldInbox`](super::WorldInbox)).
    pub(super) unloads: &'a mut BTreeSet<ChunkPos>,
    /// The inbox's open fall ([`WorldInbox::fall`](super::WorldInbox::fall)), and the falls closed
    /// this frame.
    pub(super) fall: &'a mut Option<StructureFell>,
    pub(super) fell: Vec<StructureFell>,
    /// Every write of the world goes through it, so the light follows (ADR 0042).
    pub(super) light: &'a mut LightWorker,
    /// Chunks an edit ack touched: remeshed together at the end.
    pub(super) remesh: BTreeSet<ChunkPos>,
    /// Chunks the server's changes touched: meshed off the frame, each set shown together.
    pub(super) remesh_later: Together,
    /// The most chunks of such a set (`MeshingSettings::max_shown_together`).
    pub(super) most_together: usize,
    pub(super) loaded: usize,
    pub(super) changed: usize,
    pub(super) dropped: usize,
    /// Changes that skipped a revision of their chunk, now stale.
    pub(super) gaps: usize,
    /// A block id outside the installed registry, in a chunk or a block change: invalid server
    /// data (ADR 0012, decision D11), which ends the connection.
    pub(super) unknown_block: Option<BlockId>,
    /// One more chunk than an honest server leaves with the client, which ends
    /// the connection.
    pub(super) too_much: bool,
}

/// The layer of a chunk many changes write ([`Arrivals::cells_changed`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Layer {
    Blocks,
    Fluids,
}

impl Arrivals<'_> {
    /// A chunk from the server (already counted for its ack): if valid, it cancels a pending
    /// unload of it, replaces the client's copy and the predictions in it and is queued for
    /// meshing with its neighbours; a block id outside the registry ends the connection
    /// ([`Self::unknown_block`]), and so does one more chunk than `most` ([`Self::too_much`]);
    /// any other invalid one is logged and dropped (the area stays as it was: an unload pending
    /// for it still happens).
    pub(super) fn chunk_data(
        &mut self,
        pos: ChunkPos,
        revision: ChunkRevision,
        payload: &ChunkPayload,
        layers: [Option<&ChunkPayload>; 2],
        sky: SkyMask,
        biomes: &ChunkBiomes,
        most: usize,
    ) {
        match decode_cells(pos, payload, layers, self.registry) {
            Ok(chunk) => {
                // Newer than any unload of it received before (ordered channel).
                self.unloads.remove(&pos);
                // The chunks held once this one is, those the server unloaded left out.
                let new = usize::from(self.revisions.get(pos).is_none());
                if self.revisions.held.len() - self.unloads.len() + new > most {
                    self.too_much = true;
                    return;
                }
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
                self.revisions.hold(pos, revision, &self.world);
                self.biomes.hold(pos, biomes);
                self.above.set(pos, sky);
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

    /// The open mask of chunk `pos` is now `sky` (ADR 0042): its stack top re-seeded
    /// when it is held; the meshes whose light changed are rebuilt with the frame's others.
    pub(super) fn sky_changed(&mut self, pos: ChunkPos, sky: SkyMask) {
        self.light.set_sky(pos, sky.columns());
        // One not held is forgotten by no unload.
        if self.revisions.get(pos).is_some() {
            self.above.set(pos, sky);
        }
    }

    /// Whether a change bringing `chunk` to `revision` is to be applied: the chunk is held and
    /// the revision newer than the held one (a gap is applied, the chunk marked stale).
    fn is_news(&mut self, chunk: ChunkPos, revision: ChunkRevision) -> bool {
        let Some(held) = self.revisions.get(chunk) else {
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
                debug!(?chunk, ?revision, ?held, "missed chunk revisions");
                self.gaps += 1;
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
        if self.predicted.server_changed(pos, contents) {
            self.write(pos, contents);
            self.remesh_later
                .join(pos.chunks_to_remesh(), self.most_together);
        }
        // After the write: a chunk of one block takes memory with its second.
        self.revisions.hold(pos.chunk(), revision, &self.world);
        self.changed += 1;
    }

    /// A change that cannot be written: dropped, its chunk marked stale.
    fn refuse_change(&mut self, pos: BlockPos) {
        self.revisions.stale.insert(pos.chunk());
        self.dropped += 1;
    }

    /// A cell change (`BlockChanged`, a single block; `CellChanged`, two parts):
    /// checked against the held revision ([`Self::is_news`]), then against the registry (an
    /// unknown id is never written and ends the connection; two parts making no cell are
    /// dropped and the chunk marked stale), then applied. The cell's fluid stays or is
    /// displaced by the rule the server applied (ADR 0047): it sends no message for it.
    pub(super) fn cell_changed(&mut self, pos: BlockPos, cell: Cell, revision: ChunkRevision) {
        if !self.is_news(pos.chunk(), revision) {
            return;
        }
        if let Some(unknown) = [cell.first, cell.second]
            .into_iter()
            .find(|&block| !self.registry.contains(block))
        {
            // The registry is the server's: an id outside it is invalid server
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
    pub(super) fn close_fall(&mut self) {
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
    pub(super) fn cells_changed(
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
            // The open fall's copy of what goes, as it was before the change.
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
    pub(super) fn edit_ack(&mut self, seq: u32, result: EditResult) {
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
        let ended = self.predicted.acknowledge(seq, refused);
        self.remesh
            .extend(put_back(&mut self.world, self.light, ended));
    }

    /// Writes `contents` at `pos`, its light following (ADR 0042); the caller remeshes what it
    /// touches.
    fn write(&mut self, pos: BlockPos, contents: Contents) {
        self.light
            .write(&mut self.world, pos, contents.cell, contents.fluid);
    }
}

/// Shows what the server holds in the cells of `ended` predictions, their light following (ADR
/// 0042); returns the chunks to remesh, none where the prediction was right.
pub(super) fn put_back(
    world: &mut Mut<'_, VoxelWorld>,
    light: &mut LightWorker,
    ended: Vec<(BlockPos, Contents)>,
) -> BTreeSet<ChunkPos> {
    let mut remesh = BTreeSet::new();
    for (pos, contents) in ended {
        let shown = world.cell(pos).zip(world.fluid(pos));
        if shown.is_some_and(|shown| shown != (contents.cell, contents.fluid)) {
            light.write(world, pos, contents.cell, contents.fluid);
            remesh.extend(pos.chunks_to_remesh());
        }
    }
    remesh
}

/// The `ChunkAck` counts acknowledging `received` chunks: one ack, split only past
/// `u16::MAX` (never with the server's window of at most 256), none for zero.
pub(super) fn chunk_acks(mut received: usize) -> impl Iterator<Item = u16> {
    std::iter::from_fn(move || {
        let count = u16::try_from(received).unwrap_or(u16::MAX);
        received -= usize::from(count);
        (count > 0).then_some(count)
    })
}

/// An edit ack as the client may use it: a refusal's `actual` block must be in the registry of
/// `block_count` ids (INV-16, as every block the server sends); else `Err` with that block,
/// invalid server data.
pub(super) fn trusted_ack(result: EditResult, block_count: usize) -> Result<EditResult, BlockId> {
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
pub(super) fn is_blocks_cell(registry: &BlockRegistry, cell: Cell) -> bool {
    registry.is_normal_cell(cell)
        && ![cell.first, cell.second]
            .into_iter()
            .any(|part| registry.is(part, BlockFlags::LIQUID))
}
