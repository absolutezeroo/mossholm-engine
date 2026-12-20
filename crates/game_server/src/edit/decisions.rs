//! The server's decisions on edit requests, handed outside (owner's audit V3, D12 O02-c):
//! each verdict with its typed reason and what the server read when it decided (the cell the
//! edit changes, its content and its chunk's revision then), which the wire does not carry
//! (`EditResult::Rejected` names a cell read after the whole frame, never a reason).
//!
//! Off unless a binary installs a sink ([`publish_edit_decisions`]): the `game` binary hands
//! its host's decisions to its client's block inspector, in the same process. Without a sink
//! a frame records nothing (one `Option` test per request). Nothing here goes on the wire: a
//! remote client's inspector keeps saying the reason is unknown (D12.3 allows it; carrying it
//! would be a protocol change and an ADR amendment, with B3-2b's guard).

use bevy::prelude::*;
use game_protocol::Edit;
use game_voxel::{BlockPos, Cell, ChunkRevision};

use super::EditRejection;

/// What the server read when it decided: the cell the edit changes (once the reach was
/// checked: never a cell beyond it), what it held then, and its chunk's revision then.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ObservedEdit {
    pub pos: BlockPos,
    pub cell: Cell,
    pub revision: Option<ChunkRevision>,
}

/// One edit request decided.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EditDecision {
    /// The link it came from.
    pub link: Entity,
    /// That link is the `game` binary's own host (`HostLink`).
    pub host: bool,
    pub seq: u32,
    pub edit: Edit,
    /// `None` when accepted.
    pub refusal: Option<EditRejection>,
    /// Absent when the request was refused before the cell it changes was decided.
    pub observed: Option<ObservedEdit>,
    /// Its rank among the frame's decided requests, every link's (0: first).
    pub rank: usize,
}

/// Where the decisions go.
#[derive(Resource)]
pub(crate) struct EditDecisionSink(pub(crate) Box<dyn FnMut(&EditDecision) + Send + Sync>);

/// Calls `sink` with every edit request the server decides, in order, at the end of the frame
/// that decided it. Call it once, after `add_server_plugins`. `sink` runs in the tick: it must
/// never block (INV-09); hand the decision to a bounded mailbox (the `game` binary uses
/// `game_client::edit_decisions::EditDecisionPublisher`).
pub fn publish_edit_decisions(
    app: &mut App,
    sink: impl FnMut(&EditDecision) + Send + Sync + 'static,
) -> &mut App {
    app.insert_resource(EditDecisionSink(Box::new(sink)))
}
