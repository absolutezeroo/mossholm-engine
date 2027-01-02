//! The block inspector: what the client knows of the block under
//! the crosshair, and of the local player's last edits, in the F3 overlay and `game/status`.
//!
//! The block: the registry's own description of its state (`game_content::describe::describe_state`,
//! the content report's words: canonical key, id, flags, the support each face offers, its
//! light), its type, the pack its namespace names (the client holds the server's registry, so
//! the pack's file is known only off-game: `cargo xtask content-report`), and how many
//! selection and collision boxes it has where it stands (`game_sim::selection_in`,
//! `collision_in`: a corner, a connected block's arms). A mixed cell names the part the hit
//! lands on and the other.
//!
//! The edits: the client's prediction, with a placement's resolver steps, kept apart from the
//! server's answer ([`EditTrace`](crate::net::edit_trace::EditTrace)): "unknown" before the
//! ack, the reason "not sent" by a remote server, the integrated server's own reason in single
//! player. The integrated server also says why the block did what it did
//! ([`super::block_reports`]), already in words. Everything else is turned into text here, with the registry, so the overlay and the
//! agent channel say the same words.

use game_content::describe::{FACE_NAMES, StateDescription, describe_state};
use game_protocol::PROTOCOL_VERSION;
use game_sim::{
    Edit, Obstruction, PlaceBranch, PlaceStep, PlaceTrace, VoxelWorld, collision_in, part_at,
    selection_in,
};
use game_voxel::{BlockId, BlockPos, BlockRegistry, Cell, Face, raycast::RayHit};

use super::block_reports::BlockReports;
use crate::net::edit_trace::{EditTrace, ServerAnswer, TracedEdit};
use crate::player::aim::hit_fraction;

/// The edits the F3 overlay lists (all of them go to `game/status`).
pub const OVERLAY_EDITS: usize = 2;

/// The block under the crosshair.
#[derive(Clone, Debug, PartialEq)]
pub struct InspectedBlock {
    pub pos: BlockPos,
    /// The block hit: a mixed cell's part the hit lands on (`game_sim::part_at`), else the
    /// cell's block.
    pub state: StateDescription,
    /// Its block type's name (`ns:block`), none for a row of no type.
    pub block_type: Option<String>,
    /// The namespace of its key: the pack that defines it.
    pub pack: String,
    /// A mixed cell's other part.
    pub other_part: Option<StateDescription>,
    /// Boxes of the hit block's selection and collision shapes where it stands (with the
    /// corner or arms its neighbours give it).
    pub selection_boxes: usize,
    pub collision_boxes: usize,
}

/// One traced edit, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectedEdit {
    pub seq: Option<u32>,
    pub tick: u32,
    /// What was asked: `place ns:block against 1 0 1 (up)`.
    pub action: String,
    /// The client's prediction (always labelled so).
    pub prediction: String,
    /// A placement's resolver steps, one sentence each.
    pub steps: Vec<String>,
    /// What the server answered, as far as this client knows.
    pub server: String,
}

/// The inspector's part of the debug status.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InspectorStatus {
    pub target: Option<InspectedBlock>,
    /// What the integrated server says of that block: what it hears and waits for, its last decisions.
    /// Empty against a remote server, and while the overlay is hidden.
    pub decided: Vec<String>,
    /// Newest first.
    pub edits: Vec<InspectedEdit>,
}

impl InspectorStatus {
    /// What the inspector shows now: the block `target` hits in `world`, what `reports` has of it, and
    /// every traced edit, newest first.
    #[must_use]
    pub fn gather(
        world: &VoxelWorld,
        registry: &BlockRegistry,
        target: Option<&RayHit>,
        trace: Option<&EditTrace>,
        reports: Option<&BlockReports>,
    ) -> Self {
        let decided = target.zip(reports);
        Self {
            target: target.and_then(|hit| inspect_block(world, registry, hit)),
            decided: decided
                .map_or_else(Vec::new, |(hit, reports)| reports.lines(hit.block).to_vec()),
            edits: trace.map_or_else(Vec::new, |trace| {
                trace
                    .entries()
                    .rev()
                    .map(|edit| inspect_edit(registry, edit))
                    .collect()
            }),
        }
    }
}

/// The block `hit` lands on, as the registry describes it; none when its cell is not held or
/// its id unknown.
#[must_use]
pub fn inspect_block(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    hit: &RayHit,
) -> Option<InspectedBlock> {
    let cell = world.cell(hit.block)?;
    let (part, other) = if cell.is_mixed() {
        let part = hit
            .face
            .and_then(|face| part_at(registry, cell, face, hit_fraction(hit)))
            .unwrap_or(cell.first);
        let other = if part == cell.first {
            cell.second
        } else {
            cell.first
        };
        (part, Some(other))
    } else {
        (cell.first, None)
    };
    let state = describe_state(registry, part)?;
    let block_type = registry
        .block_type(part)
        .and_then(|block_type| registry.type_name(block_type))
        .map(str::to_owned);
    let pack = state
        .key
        .split_once(':')
        .map_or("", |(namespace, _)| namespace)
        .to_owned();
    Some(InspectedBlock {
        pos: hit.block,
        block_type,
        pack,
        other_part: other.and_then(|other| describe_state(registry, other)),
        selection_boxes: selection_in(world, registry, part, hit.block).boxes().len(),
        collision_boxes: collision_in(world, registry, part, hit.block).boxes().len(),
        state,
    })
}

/// `edit` in words, its cells named with `registry`.
#[must_use]
pub fn inspect_edit(registry: &BlockRegistry, edit: &TracedEdit) -> InspectedEdit {
    let prediction = match &edit.prediction {
        Ok(applied) => {
            // The rest of a block of several cells (ADR 0056).
            let others = match applied.others.len() {
                0 => String::new(),
                1 => ", with 1 other cell".to_owned(),
                others => format!(", with {others} other cells"),
            };
            format!(
                "predicted: {} -> {} at {}{others}",
                cell_text(registry, applied.old),
                cell_text(registry, applied.new),
                pos_text(applied.pos)
            )
        }
        Err(error) => match PlaceTrace::deciding(&edit.steps) {
            // The step that decided, for a placement (none when a rule without a step of its
            // own refused it: a cell not loaded, an unknown block).
            Some(step) => format!(
                "predicted: refused, {error} ({})",
                step_text(registry, step)
            ),
            None => format!("predicted: refused, {error}"),
        },
    };
    InspectedEdit {
        seq: edit.seq,
        tick: edit.tick,
        action: action_text(registry, &edit.edit),
        prediction,
        steps: edit
            .steps
            .iter()
            .map(|step| step_text(registry, step))
            .collect(),
        server: server_text(registry, edit),
    }
}

/// The inspector's lines for the F3 overlay: the block under the crosshair, then the
/// [`OVERLAY_EDITS`] newest edits.
#[must_use]
pub fn overlay_lines(status: &InspectorStatus) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(block) = &status.target {
        lines.push(format!(
            "Inspect: {} #{} (pack {})",
            block.state.key, block.state.id.0, block.pack
        ));
        lines.push(format!(
            "  {}; boxes: {} selection, {} collision",
            block.state.summary(),
            block.selection_boxes,
            block.collision_boxes
        ));
        if let Some(other) = &block.other_part {
            lines.push(format!("  other part: {} #{}", other.key, other.id.0));
        }
        lines.extend(status.decided.iter().map(|line| format!("  {line}")));
    }
    for edit in status.edits.iter().take(OVERLAY_EDITS) {
        let seq = edit
            .seq
            .map_or_else(|| "not sent".to_owned(), |seq| format!("#{seq}"));
        lines.push(format!("Edit {seq}: {}", edit.action));
        lines.push(format!("  {}", edit.prediction));
        lines.push(format!("  {}", edit.server));
    }
    lines
}

/// A cell's block, or its two parts: `ns:block`, `a + b`.
pub(super) fn cell_text(registry: &BlockRegistry, cell: Cell) -> String {
    let key = |id: BlockId| {
        registry
            .state_key(id)
            .or_else(|| registry.name(id).map(str::to_owned))
            .unwrap_or_else(|| format!("unknown #{}", id.0))
    };
    if cell.is_mixed() {
        format!("{} + {}", key(cell.first), key(cell.second))
    } else {
        key(cell.first)
    }
}

pub(super) fn pos_text(pos: BlockPos) -> String {
    format!("{} {} {}", pos.x, pos.y, pos.z)
}

fn face_text(face: Face) -> &'static str {
    FACE_NAMES[face as usize]
}

fn action_text(registry: &BlockRegistry, edit: &Edit) -> String {
    match *edit {
        Edit::Break { block } => format!("break {}", pos_text(block)),
        Edit::BreakPart { block, face, .. } => {
            format!("break a part of {} ({})", pos_text(block), face_text(face))
        }
        Edit::Place {
            against,
            face,
            block,
            ..
        } => format!(
            "place {} against {} ({})",
            cell_text(registry, Cell::single(block)),
            pos_text(against),
            face_text(face)
        ),
        Edit::Interact { block, .. } => format!("interact with {}", pos_text(block)),
        Edit::Scoop { cell, expected } => format!(
            "take {} from {}",
            cell_text(registry, Cell::single(expected)),
            pos_text(cell)
        ),
        Edit::Pour {
            against,
            face,
            fluid,
        } => format!(
            "pour {} against {} ({})",
            cell_text(registry, Cell::single(fluid)),
            pos_text(against),
            face_text(face)
        ),
    }
}

/// One resolver step in a sentence.
fn step_text(registry: &BlockRegistry, step: &PlaceStep) -> String {
    let yes_no = |value: bool| if value { "yes" } else { "no" };
    match *step {
        PlaceStep::Aimed { pos, cell } => {
            format!("aimed at {}: {}", pos_text(pos), cell_text(registry, cell))
        }
        PlaceStep::Hit { on_selection } => {
            format!("hit on the aimed block's surface: {}", yes_no(on_selection))
        }
        PlaceStep::Incoming { state } => {
            format!("state chosen: {}", cell_text(registry, Cell::single(state)))
        }
        PlaceStep::Against { solid } => {
            format!("aimed block solid, to place beside it: {}", yes_no(solid))
        }
        PlaceStep::Beside { pos, cell } => format!(
            "beside the aimed block, {}: {}",
            pos_text(pos),
            cell_text(registry, cell)
        ),
        PlaceStep::Destination {
            branch,
            pos,
            before,
        } => format!(
            "destination {} ({}), held {}",
            pos_text(pos),
            branch_text(branch),
            cell_text(registry, before)
        ),
        PlaceStep::Room { cells, taken } => match taken {
            None => format!("room for its {cells} other cells: yes"),
            Some((pos, cell)) => format!(
                "room for its {cells} other cells: no, {} holds {}",
                pos_text(pos),
                cell_text(registry, cell)
            ),
        },
        PlaceStep::Support {
            needs,
            across,
            neighbour,
            stands,
        } => format!(
            "support: needs its {} face on {} ({}): {}",
            face_text(needs),
            pos_text(across),
            cell_text(registry, neighbour),
            if stands { "offered" } else { "not offered" }
        ),
        PlaceStep::Players(obstruction) => match obstruction {
            Obstruction::Free => "players: none in the way".to_owned(),
            Obstruction::WrittenState => "players: one inside the block written".to_owned(),
            Obstruction::Neighbour => {
                "players: a neighbour's corner or arm would close on one".to_owned()
            }
        },
    }
}

fn branch_text(branch: PlaceBranch) -> &'static str {
    match branch {
        PlaceBranch::ReplaceAimed => "replaces the aimed block",
        PlaceBranch::CompleteAimed => "completes the aimed half",
        PlaceBranch::PairAimed => "shares the aimed half's cell",
        PlaceBranch::Beside => "beside the aimed block",
        PlaceBranch::CompleteBeside => "completes the half beside",
        PlaceBranch::PairBeside => "shares the cell beside with its half",
    }
}

/// The server's answer, and its reason only where the server gave it.
fn server_text(registry: &BlockRegistry, edit: &TracedEdit) -> String {
    let mut text = match edit.answer {
        ServerAnswer::NotSent => "server: not sent".to_owned(),
        // The integrated server's decision can come before the ack (an in-process mailbox).
        ServerAnswer::Awaiting if edit.confirmed.is_some() => {
            "server: decided (its ack not received yet)".to_owned()
        }
        ServerAnswer::Awaiting => "server: unknown (no answer yet)".to_owned(),
        ServerAnswer::Accepted => "server: accepted".to_owned(),
        ServerAnswer::Rejected { pos, actual } => format!(
            "server: refused, {} holds {}",
            pos_text(pos),
            cell_text(registry, actual)
        ),
        ServerAnswer::NoAnswer => {
            // The client's deduction, never a reason the server gave.
            "server: no answer (a later edit was answered first, or the wait was too long: \
             presumably dropped past its per-frame cap of edits)"
                .to_owned()
        }
        ServerAnswer::ChunkReplaced => {
            "server: its chunk came again before the answer (prediction dropped)".to_owned()
        }
    };
    match &edit.confirmed {
        Some(decision) => {
            if let Some(reason) = &decision.refusal {
                text.push_str(&format!("; reason: {reason}"));
            }
            if let Some(observed) = decision.observed {
                let revision = observed
                    .revision
                    .map_or_else(|| "none".to_owned(), |revision| revision.to_string());
                text.push_str(&format!(
                    "; it read {} at {}, chunk revision {revision}",
                    cell_text(registry, observed.cell),
                    pos_text(observed.pos)
                ));
            }
        }
        None if matches!(edit.answer, ServerAnswer::Rejected { .. }) => {
            text.push_str(&format!(
                "; reason not sent by the server (protocol v{PROTOCOL_VERSION})"
            ));
        }
        None => {}
    }
    if let Some(held) = edit.held_revision {
        text.push_str(&format!("; held revision {held} when predicted"));
    }
    text
}

#[cfg(test)]
mod tests {
    use game_sim::{Applied, EditError};
    use game_voxel::{ChunkPos, ChunkStorage};

    use super::*;
    use crate::net::edit_decisions::{ObservedCell, ServerEditDecision};

    fn registry() -> BlockRegistry {
        crate::content::load_shipped_registry().expect("shipped content loads")
    }

    fn id(registry: &BlockRegistry, key: &str) -> BlockId {
        registry
            .resolve_name(key)
            .and_then(|full| registry.id_of(&full))
            .unwrap_or_else(|| panic!("no {key}"))
    }

    const AT: BlockPos = BlockPos::new(1, 1, 1);

    fn hit(pos: BlockPos) -> RayHit {
        RayHit {
            block: pos,
            face: Some(Face::PosY),
            point: [1.5, 2.0, 1.5],
            distance: 1.0,
        }
    }

    /// The block under the crosshair is described by the registry, with its pack and shapes.
    #[test]
    fn the_block_under_the_crosshair_is_described() {
        let registry = registry();
        let stone = id(&registry, "mossholm_survival:stone");
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        world.set_block(AT, stone);
        let block = inspect_block(&world, &registry, &hit(AT)).expect("held");
        assert_eq!(block.state.id, stone);
        assert_eq!(block.state.key, "mossholm_survival:stone");
        assert_eq!(block.pack, "mossholm_survival");
        assert_eq!(block.block_type.as_deref(), Some("mossholm_survival:stone"));
        assert_eq!((block.selection_boxes, block.collision_boxes), (1, 1));
        assert_eq!(block.other_part, None);
        let lines = overlay_lines(&InspectorStatus {
            target: Some(block),
            decided: vec!["signal 3".to_owned()],
            edits: Vec::new(),
        });
        assert_eq!(lines.last().map(String::as_str), Some("  signal 3"));
        assert_eq!(
            lines.first().map(String::as_str),
            Some(
                format!(
                    "Inspect: mossholm_survival:stone #{} (pack mossholm_survival)",
                    stone.0
                )
                .as_str()
            )
        );
        // A cell not held is not described.
        assert_eq!(
            inspect_block(&world, &registry, &hit(BlockPos::new(99, 1, 1))),
            None
        );
    }

    fn traced(registry: &BlockRegistry, answer: ServerAnswer) -> TracedEdit {
        let stone = id(registry, "mossholm_survival:stone");
        TracedEdit {
            tick: 7,
            edit: Edit::Break { block: AT },
            seq: Some(3),
            prediction: Ok(Applied {
                pos: AT,
                old: Cell::single(stone),
                new: Cell::single(BlockId::AIR),
                old_fluid: BlockId::AIR,
                new_fluid: BlockId::AIR,
                others: Vec::new(),
            }),
            steps: Vec::new(),
            held_revision: Some(5),
            answer,
            confirmed: None,
        }
    }

    /// The prediction and the server's answer stay apart; a refusal's reason is "not sent"
    /// by a remote server and the integrated server's own when it gave one; before the ack
    /// the answer is unknown.
    #[test]
    fn the_prediction_and_the_servers_answer_are_told_apart() {
        let registry = registry();
        let stone = id(&registry, "mossholm_survival:stone");
        let awaiting = inspect_edit(&registry, &traced(&registry, ServerAnswer::Awaiting));
        assert_eq!(awaiting.action, "break 1 1 1");
        assert_eq!(
            awaiting.prediction,
            "predicted: mossholm_survival:stone -> mossholm:air at 1 1 1"
        );
        assert_eq!(
            awaiting.server,
            "server: unknown (no answer yet); held revision 5 when predicted"
        );
        let rejected = ServerAnswer::Rejected {
            pos: AT,
            actual: Cell::single(stone),
        };
        let remote = inspect_edit(&registry, &traced(&registry, rejected));
        assert_eq!(
            remote.server,
            format!(
                "server: refused, 1 1 1 holds mossholm_survival:stone; reason not sent by the \
                 server (protocol v{PROTOCOL_VERSION}); held revision 5 when predicted"
            )
        );
        let mut solo = traced(&registry, rejected);
        solo.confirmed = Some(ServerEditDecision {
            seq: 3,
            refusal: Some("block is unbreakable".to_owned()),
            observed: Some(ObservedCell {
                pos: AT,
                cell: Cell::single(stone),
                revision: Some(6),
            }),
        });
        assert_eq!(
            inspect_edit(&registry, &solo).server,
            "server: refused, 1 1 1 holds mossholm_survival:stone; reason: block is \
             unbreakable; it read mossholm_survival:stone at 1 1 1, chunk revision 6; held \
             revision 5 when predicted"
        );
    }

    /// A placement refused by the client names the step that decided.
    #[test]
    fn a_refused_placement_names_its_deciding_step() {
        let registry = registry();
        let stone = id(&registry, "mossholm_survival:stone");
        let edit = TracedEdit {
            tick: 1,
            edit: Edit::Place {
                against: AT,
                face: Face::PosY,
                block: stone,
                aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
            },
            seq: None,
            prediction: Err(EditError::NoSupport),
            steps: vec![
                PlaceStep::Aimed {
                    pos: AT,
                    cell: Cell::single(BlockId::AIR),
                },
                PlaceStep::Against { solid: false },
            ],
            held_revision: None,
            answer: ServerAnswer::NotSent,
            confirmed: None,
        };
        let inspected = inspect_edit(&registry, &edit);
        assert_eq!(
            inspected.action,
            "place mossholm_survival:stone against 1 1 1 (up)"
        );
        assert_eq!(
            inspected.prediction,
            "predicted: refused, no solid block to place against (aimed block solid, to place \
             beside it: no)"
        );
        assert_eq!(inspected.server, "server: not sent");
        assert_eq!(inspected.steps.len(), 2);
    }
}
