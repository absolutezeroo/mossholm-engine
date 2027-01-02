//! The messages received and not applied yet, and the memory they hold.

use std::collections::{BTreeSet, VecDeque};

use bevy::prelude::*;
use game_protocol::{ChunkPayload, CommandOutcome, DeathPart, WorldToClient};
use game_voxel::ChunkPos;
use lightyear::prelude::client::Disconnect;

use crate::terrain::fall::StructureFell;
use crate::texts::Said;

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
/// client disconnects itself (a hostile host could take all of a guest's memory).
#[derive(Resource, Default, Debug)]
pub struct WorldInbox {
    /// Messages in arrival order.
    pub(super) queue: Waiting,
    /// Chunks the server unloaded, not removed yet: held ones only, so no more than those.
    pub(super) unloads: BTreeSet<ChunkPos>,
    /// The structure falling now (ADR 0045): opened by a `StructureCollapsed`, the
    /// cells the `BlocksChanged` after it remove copied as they were, closed by any other
    /// message or an empty inbox (its changes may span frames under the arrival budget).
    pub(super) fall: Option<StructureFell>,
}

/// The messages waiting, and the bytes they take in memory.
#[derive(Default, Debug)]
pub(super) struct Waiting {
    pub(super) messages: VecDeque<Received>,
    pub(super) bytes: usize,
}

/// A message, the link (entity) it came from (for its ack), and when (`game_profiler::now`).
#[derive(Debug)]
pub(super) struct Received {
    pub(super) link: Entity,
    pub(super) at: u64,
    pub(super) message: WorldToClient,
}

impl Waiting {
    pub(super) fn push(&mut self, link: Entity, at: u64, message: WorldToClient) {
        self.bytes += memory_of(&message);
        self.messages.push_back(Received { link, at, message });
    }

    pub(super) fn pop(&mut self) -> Option<Received> {
        let received = self.messages.pop_front()?;
        self.bytes -= memory_of(&received.message);
        Some(received)
    }

    /// Ends the connection to `link` for what its server sent, telling the player the text `why`:
    /// nothing more of it is applied.
    pub(super) fn refuse(
        &mut self,
        link: Entity,
        why: &'static str,
        commands: &mut Commands<'_, '_>,
    ) {
        *self = Self::default();
        crate::session::notify(commands, Said::text(why));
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
            biomes,
            ..
        } => {
            let layers = parts.as_ref().map_or(0, chunk) + fluids.as_ref().map_or(0, chunk);
            chunk(payload) + layers + biomes.heap_bytes()
        }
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
        | WorldToClient::SavesStopped
        | WorldToClient::StaysInRealm
        | WorldToClient::DayTime(_)
        | WorldToClient::ItemBroke(_)
        | WorldToClient::PlayersHarmPlayers(_)
        | WorldToClient::Weather(_) => 0,
        WorldToClient::EnterRealm(told) => {
            (told.realm.as_ref()).map_or(0, |name| name.as_str().len())
        }
        WorldToClient::Gauges(now) => size_of_val(now.gauges.as_slice()),
        WorldToClient::Lying { events } => size_of_val(events.as_slice()),
        WorldToClient::Flights { events } => size_of_val(events.as_slice()),
        // Its name.
        WorldToClient::Particles(started) => started.effect.as_str().len(),
        WorldToClient::Sound(started) => started.sound.as_str().len(),
        WorldToClient::Notice { text, .. } => text.as_str().len(),
        WorldToClient::EmotesOffered { emotes } => (emotes.as_slice().iter())
            .map(|emote| size_of_val(emote) + emote.as_str().len())
            .sum(),
        WorldToClient::Died { words, lines } => {
            let names = lines.as_slice().iter().map(|line| match &line.what {
                DeathPart::Harm { harm: name, .. } | DeathPart::Ended { status: name } => {
                    size_of_val(line) + name.as_str().len()
                }
            });
            words.as_ref().map_or(0, |words| words.as_str().len()) + names.sum::<usize>()
        }
    };
    size_of::<Received>() + pointed
}

impl WorldInbox {
    /// The land shown is left: what waited to be taken out of it goes with it. The messages stay, which are all of the
    /// next one.
    pub(in crate::net) fn leave_land(&mut self) {
        self.unloads.clear();
        self.fall = None;
    }

    /// Whether the answer to an edit arrived and waits its turn.
    pub(super) fn holds_an_ack(&self) -> bool {
        self.queue
            .messages
            .iter()
            .any(|received| matches!(received.message, WorldToClient::EditAck { .. }))
    }

    /// Messages received and not applied yet.
    pub fn waiting(&self) -> usize {
        self.queue.messages.len()
    }

    /// Unloads received and not done yet.
    #[cfg(test)]
    pub fn pending_unloads(&self) -> usize {
        self.unloads.len()
    }
}
