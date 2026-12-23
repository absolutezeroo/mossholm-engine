//! A placement's decision, step by step (owner's audit V3, D12 O02-a): what [`resolve_place`]
//! read and which branch it took, for the block inspector (the client's own prediction) and
//! the server's decisions. The rule stays in the resolver: an observer only receives facts,
//! never changes the result.
//!
//! [`resolve_place`] is [`resolve_place_traced`] with the empty observer `()`, whose `step`
//! does nothing: after monomorphization the untraced resolver is the same code as before, so
//! the game pays nothing for the trace it does not ask for.
//!
//! [`resolve_place`]: super::resolve_place
//! [`resolve_place_traced`]: super::resolve_place_traced

use game_voxel::{BlockId, BlockPos, Cell, Face};

/// How the resolver chose the destination (`resolve_place`'s module doc, step 1).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlaceBranch {
    /// The aimed block is `REPLACEABLE`: the incoming block takes its cell.
    ReplaceAimed,
    /// The other half of the same half-cell block, clicked on its open face: the aimed cell
    /// takes the block's `double` state.
    CompleteAimed,
    /// A half of another block clicked on a half's open face: the two share the aimed cell (a
    /// mixed cell, step M3).
    PairAimed,
    /// Beside the aimed block, in air or a replaceable block.
    Beside,
    /// Beside, completing the other half of the same block there.
    CompleteBeside,
    /// Beside, into a half of another block there (a mixed cell).
    PairBeside,
}

/// What stopped a placement for a player, if anything (`resolve_place`'s step 4).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Obstruction {
    /// No player in the way.
    Free,
    /// A player's box overlaps the collision boxes of the state written.
    WrittenState,
    /// A horizontal neighbour whose shape its neighbours choose (a corner, a connected block's
    /// arms) would take a shape around a player once the cell is written.
    Neighbour,
}

/// One fact the resolver read or decided, in the order it decides (`resolve_place`'s module
/// doc). `Copy` and allocation-free: an observer may keep or drop them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlaceStep {
    /// The aimed cell as the resolver read it (the client's `against`, never rewritten).
    Aimed { pos: BlockPos, cell: Cell },
    /// Whether the aim's hit lies on the named face of the aimed cell's selection (else the
    /// target changed since the click: `EditError::TargetChanged`).
    Hit { on_selection: bool },
    /// The state `placement_state` chose for the incoming block (before a completion).
    Incoming { state: BlockId },
    /// Placing beside the aimed block needs it `SOLID` (something to place against); `false`
    /// is the first of the two `EditError::NoSupport` rules.
    Against { solid: bool },
    /// The cell beside the aimed block, across the face clicked, as read: a placement beside
    /// is refused `EditError::Occupied` right after this step when it is neither air, a
    /// replaceable block, nor a half the incoming one completes or shares.
    Beside { pos: BlockPos, cell: Cell },
    /// The destination chosen, and the cell there before the placement.
    Destination {
        branch: PlaceBranch,
        pos: BlockPos,
        before: Cell,
    },
    /// The other cells a block of several ones needs (ADR 0056): how many, and the first one that
    /// is not free, with what it holds: a placement is refused `EditError::Occupied` for it.
    /// Absent for a block of one cell.
    Room {
        cells: usize,
        taken: Option<(BlockPos, Cell)>,
    },
    /// The support the state written needs: its needed face, the neighbour across it and
    /// whether that neighbour offers a support covering the needed area; `false` is the
    /// second `EditError::NoSupport` rule. Absent for a state that needs none; for a block of
    /// several cells, the first part that lacks its own, else the first that needs one.
    Support {
        needs: Face,
        across: BlockPos,
        neighbour: Cell,
        stands: bool,
    },
    /// The players' check on the state written and its neighbours.
    Players(Obstruction),
}

impl PlaceStep {
    /// Whether this step refused the placement. `Beside` counts as one only as the last step
    /// (the cell beside was occupied): the resolver goes on past it otherwise.
    #[must_use]
    pub fn failed(&self) -> bool {
        match *self {
            Self::Hit { on_selection } => !on_selection,
            Self::Against { solid } => !solid,
            Self::Beside { .. } => true,
            Self::Room { taken, .. } => taken.is_some(),
            Self::Support { stands, .. } => !stands,
            Self::Players(obstruction) => obstruction != Obstruction::Free,
            Self::Aimed { .. } | Self::Incoming { .. } | Self::Destination { .. } => false,
        }
    }
}

/// Receives each [`PlaceStep`] of a placement as the resolver takes it. `()` is the empty
/// observer (the game's own resolver); [`PlaceTrace`] keeps them all.
pub trait PlaceObserver {
    fn step(&mut self, step: PlaceStep);
}

impl PlaceObserver for () {
    #[inline]
    fn step(&mut self, _step: PlaceStep) {}
}

/// Every step of one placement, in order (at most [`MAX_PLACE_STEPS`]: the resolver takes
/// each kind of step at most once).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PlaceTrace {
    pub steps: Vec<PlaceStep>,
}

/// The most steps one placement takes: one of each [`PlaceStep`] variant.
pub const MAX_PLACE_STEPS: usize = 9;

impl PlaceObserver for PlaceTrace {
    fn step(&mut self, step: PlaceStep) {
        // Never past the bound, even if a later resolver took a step twice.
        if self.steps.len() < MAX_PLACE_STEPS {
            self.steps.push(step);
        }
    }
}

impl PlaceTrace {
    /// The step that decided a refusal: the last one, when it failed (a hit off the aimed
    /// block, nothing solid to place against, an occupied cell beside, a support not offered,
    /// a player in the way). `None` when the last step passed: the refusal came from a rule
    /// with no step of its own (a cell not loaded or out of the world, an unknown or
    /// unplaceable block).
    #[must_use]
    pub fn deciding(steps: &[PlaceStep]) -> Option<&PlaceStep> {
        steps.last().filter(|step| step.failed())
    }

    /// The destination step, if the resolver got that far.
    #[must_use]
    pub fn destination(&self) -> Option<(PlaceBranch, BlockPos, Cell)> {
        self.steps.iter().find_map(|step| match *step {
            PlaceStep::Destination {
                branch,
                pos,
                before,
            } => Some((branch, pos, before)),
            _ => None,
        })
    }
}
