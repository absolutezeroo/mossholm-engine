//! What becomes of a settled frame: chunks to encode, journal rows, the sky, the surface, and the
//! messages of each client.

use bevy::prelude::*;
use game_protocol::{BoundedList, ChangedCell, EditResult, MAX_CHANGED_CELLS, WorldToClient};
use game_sim::{Tick, VoxelWorld};
use game_voxel::{BlockId, BlockPos, BlockRegistry, Cell, ChunkPos};

use super::FrameEdits;
use crate::mechanisms::EditRecord;
use crate::streaming::ChunkStream;
#[cfg(test)]
use crate::world::refresh_cached_payload;
use crate::world::{ChunkMessages, ChunkSaves, StaleChunks};
use game_persistence::RealmId;

impl FrameEdits {
    /// Marks each chunk the frame changed (after `settle`, before the journal and any send): its
    /// cached bytes are encoded again when a client or a checkpoint needs them, never here
    /// (INV-09: a chunk that changes at every tick would be compressed at every tick).
    pub(crate) fn mark_stale(&mut self, stale: &mut StaleChunks) {
        for chunk in std::mem::take(&mut self.touched) {
            stale.mark(chunk);
        }
    }

    /// Test helper: each chunk the frame changed re-encoded at once, for the tests that read the
    /// cached messages right after a frame.
    #[cfg(test)]
    pub(crate) fn encode(&mut self, messages: &mut ChunkMessages, world: &VoxelWorld) {
        for chunk in std::mem::take(&mut self.touched) {
            assert!(
                refresh_cached_payload(messages, world, chunk),
                "{chunk:?} could not be encoded"
            );
        }
    }

    /// Hands the frame's accepted edits to `saves`, before anything is sent: they are
    /// committed with this tick (`commit_chunk_saves`). An edit applied but not journaled
    /// halts the saves.
    pub(crate) fn journal(&mut self, saves: &mut ChunkSaves, checkpoint_edits: usize, now: Tick) {
        saves
            .of_mut(RealmId::MAIN)
            .record(self.records.iter().copied(), checkpoint_edits, now);
        if self.unjournaled {
            saves.halt("an applied edit could not be journaled");
        }
        self.journaled = true;
    }

    /// Tells the sky the frame's changed cells (ADR 0042): a column that starts or
    /// stops holding a blocker changes the masks of the loaded chunks below it. A fluid is none.
    pub(crate) fn update_sky(
        &mut self,
        sky: &mut crate::world::ServerSky,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        messages: &mut ChunkMessages,
    ) {
        for (index, record) in self.records.iter().enumerate() {
            if !self.answered.is_fluid_alone(index) {
                sky.cell_changed(world, registry, record.pos);
            }
        }
        sky.flush(messages);
        // Taken in any case: what no block reads is not kept for a later tick.
        self.turned = sky.take_turned();
    }

    /// The cells the frame changed, one named as often as it was.
    pub(crate) fn changed_cells(&self) -> impl Iterator<Item = BlockPos> + '_ {
        self.records.iter().map(|record| record.pos)
    }

    /// Tells the far view the frame's changed cells (ADR 0046 "Updates"): each block column
    /// whose top changed gets its new top and its tiles dirty from `now`. After
    /// [`Self::update_sky`]: the open sky it reads is the frame's.
    pub(crate) fn update_surface(
        &self,
        surface: &mut crate::far::ServerSurface,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        sky: &crate::world::ServerSky,
        now: game_sim::Tick,
    ) {
        let changed = self.changed_cells();
        // And those time changed before their chunk came, which no record says.
        let arrived = self.aged.arrived().iter().copied();
        surface.cells_changed(world, registry, sky, changed.chain(arrived), now);
    }

    /// The changes of the frame for a client with `stream`: those in chunks it holds (has
    /// or is receiving). A queued chunk goes out later at its latest revision; a client
    /// without a stream holds nothing.
    pub(crate) fn changes_for(
        &self,
        stream: Option<&ChunkStream>,
    ) -> std::vec::IntoIter<WorldToClient> {
        let holds = |chunk: ChunkPos| stream.is_some_and(|s| s.holds(chunk));
        let mut out = Vec::new();
        let mut next = 0;
        let singles = |range: std::ops::Range<usize>, out: &mut Vec<WorldToClient>| {
            out.extend(
                self.records
                    .get(range)
                    .unwrap_or_default()
                    .iter()
                    .filter(|record| holds(record.pos.chunk()))
                    .map(block_changed),
            );
        };
        for collapse in &self.collapses {
            singles(next..collapse.records.start, &mut out);
            if let Some((event, cells)) = collapse.messages.split_first() {
                let held = |message: &&WorldToClient| match message {
                    WorldToClient::BlocksChanged { chunk, .. } => holds(*chunk),
                    _ => false,
                };
                let mut cells = cells.iter().filter(held).cloned().peekable();
                if cells.peek().is_some() {
                    out.push(event.clone());
                    out.extend(cells);
                }
            }
            next = collapse.records.end;
        }
        if !self.flow_records.is_empty() {
            singles(next..self.flow_records.start, &mut out);
            let held = self.flowed.iter().filter(|(chunk, _)| holds(*chunk));
            out.extend(held.map(|(_, message)| message.clone()));
            next = self.flow_records.end;
        }
        let settled = self.fallen.settled();
        if !settled.is_empty() {
            singles(next..settled.start, &mut out);
            self.fallen.told(holds, &mut out);
            next = settled.end;
        }
        let signalled = &self.signalled;
        if !signalled.records.is_empty() {
            singles(next..signalled.records.start, &mut out);
            let held = signalled.messages.iter().filter(|(chunk, _)| holds(*chunk));
            out.extend(held.map(|(_, message)| message.clone()));
            next = signalled.records.end;
        }
        singles(next..self.records.len(), &mut out);
        out.into_iter()
    }

    /// The acks, sent after every change of the frame. A refusal's `actual` is read from
    /// `world` after the whole frame: an edit accepted later in the frame on the same cell
    /// reaches the client before this ack, so the ack must carry that edit's block. It is air
    /// unless the editor holds the chunk (`holds(link, chunk)`): a client is never told about
    /// a chunk it was not sent.
    pub(crate) fn acks<'a>(
        &'a self,
        world: &'a VoxelWorld,
        holds: impl Fn(Entity, ChunkPos) -> bool + 'a,
    ) -> impl Iterator<Item = (Entity, WorldToClient)> + 'a {
        self.acks.iter().map(move |&(link, seq, rejected)| {
            let result = match rejected {
                None => EditResult::Accepted,
                Some(pos) => {
                    let (actual, fluid) = holds(link, pos.chunk())
                        .then(|| world.cell(pos).zip(world.fluid(pos)))
                        .flatten()
                        .unwrap_or((Cell::single(BlockId::AIR), BlockId::AIR));
                    EditResult::Rejected {
                        pos,
                        actual: actual.first,
                        actual_second: actual.second,
                        actual_fluid: fluid,
                    }
                }
            };
            (link, WorldToClient::EditAck { seq, result })
        })
    }
}

/// A collapse's messages (ADR 0045): `event`, its `StructureCollapsed`, then per chunk (in
/// `ChunkPos` order) its cells in `BlocksChanged` of at most `MAX_CHANGED_CELLS`, each carrying
/// the revision of its last cell (a chunk's records come in revision order). A client gets those
/// of the chunks it holds, and the event with them ([`FrameEdits::changes_for`]).
pub(super) fn collapse_messages(
    event: WorldToClient,
    records: &[EditRecord],
) -> Vec<WorldToClient> {
    let mut by_chunk: std::collections::BTreeMap<ChunkPos, Vec<&EditRecord>> =
        std::collections::BTreeMap::new();
    for record in records {
        by_chunk.entry(record.pos.chunk()).or_default().push(record);
    }
    let mut out = vec![event];
    for (chunk, records) in by_chunk {
        out.extend(blocks_changed(chunk, &records));
    }
    out
}

/// The `BlocksChanged` of `records`, changes of `chunk` in revision order: at most
/// `MAX_CHANGED_CELLS` cells each, carrying the revision of its last cell.
pub(super) fn blocks_changed(
    chunk: ChunkPos,
    records: &[&EditRecord],
) -> impl Iterator<Item = WorldToClient> {
    records.chunks(MAX_CHANGED_CELLS).filter_map(move |part| {
        let cells: Vec<ChangedCell> = part
            .iter()
            .filter_map(|record| {
                let index = u16::try_from(record.pos.split().1.index()).ok()?;
                Some(ChangedCell {
                    index,
                    block: record.block,
                })
            })
            .collect();
        Some(WorldToClient::BlocksChanged {
            chunk,
            revision: part.last()?.revision,
            cells: BoundedList::new(cells)?,
        })
    })
}

/// The `BlockChanged` of an accepted edit, built when it is sent; a `CellChanged` when the
/// cell holds two parts.
pub(super) fn block_changed(record: &EditRecord) -> WorldToClient {
    if record.second == BlockId::AIR {
        WorldToClient::BlockChanged {
            pos: record.pos,
            block: record.block,
            revision: record.revision,
        }
    } else {
        WorldToClient::CellChanged {
            pos: record.pos,
            first: record.block,
            second: record.second,
            revision: record.revision,
        }
    }
}
