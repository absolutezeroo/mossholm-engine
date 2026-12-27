//! What a frame notes for whoever watches a place (`mechanisms::trace`): each mechanism's step calls one
//! of these as it decides, and what none of them said is noted once the frame has settled
//! ([`FrameEdits::tell_trace`]). Where nobody watches each is one test of an empty list, and none ever
//! writes a block.

use game_protocol::Edit;
use game_sim::{Applied, EditError, change_whole, writes_obstruct};
use game_voxel::{Aabb, BlockId, BlockPos, BlockRegistry};

use super::FlowContext;
use super::scheduled::Changing;
use crate::edit::FrameEdits;
use crate::mechanisms::ResponseUpdates;
use crate::mechanisms::around::first_part;
use crate::mechanisms::trace::{Cause, Hindrance, MechanismTrace, Note, Outcome};

/// Why [`FrameEdits::change`] put off the change of the block of `pos` from the state `from` to `to`:
/// asked again of the same world, for a block that is watched.
fn hindrance(
    ctx: &FlowContext<'_>,
    bodies: &[Aabb],
    pos: BlockPos,
    [from, to]: [BlockId; 2],
) -> Hindrance {
    match change_whole(ctx.world, ctx.registry, pos, from, to) {
        Err(EditError::NotLoaded(part)) => Hindrance::Chunk(part.chunk()),
        Ok(writes) if writes_obstruct(ctx.world, ctx.registry, &writes, bodies) => Hindrance::Body,
        _ => Hindrance::Room,
    }
}

/// What came of a change, for a note.
pub(super) fn outcome(
    ctx: &FlowContext<'_>,
    bodies: &[Aabb],
    pos: BlockPos,
    [from, to]: [BlockId; 2],
    changing: &Changing,
) -> Outcome {
    match changing {
        Changing::Made(_) => Outcome::Became(to),
        Changing::Later => Outcome::PutOff(hindrance(ctx, bodies, pos, [from, to])),
        Changing::Gone | Changing::NotCached => Outcome::Gone,
    }
}

impl FrameEdits {
    /// Notes what happens where `trace` is watched, from now on.
    pub(in crate::edit) fn follow_trace(&mut self, trace: &MechanismTrace) {
        self.notes.follow(trace);
    }

    /// A player's `edit` was accepted as `applied`, its records being those from `first` on.
    pub(in crate::edit) fn note_edit(
        &mut self,
        registry: &BlockRegistry,
        edit: Edit,
        applied: &Applied,
        first: usize,
    ) {
        self.notes.say(first..self.records.len());
        if !self.notes.watches(applied.pos) {
            return;
        }
        let (old, new) = (applied.old.first, applied.new.first);
        let (cause, block) = match edit {
            Edit::Break { .. } | Edit::BreakPart { .. } => (Cause::Broken, old),
            Edit::Place { .. } => (Cause::Placed, new),
            Edit::Interact { .. } => (Cause::Pressed, old),
        };
        let outcome = if applied.old == applied.new {
            Outcome::Stayed
        } else {
            Outcome::Became(new)
        };
        let note = Note::new(registry, (applied.pos, block), cause, outcome);
        self.notes.add(note);
    }

    /// The block of `pos` was to go from the state `from` to `to` because of `cause`, which came to
    /// `changing`, its records being those from `first` on.
    pub(super) fn note_change(
        &mut self,
        ctx: &FlowContext<'_>,
        bodies: &[Aabb],
        (pos, states): (BlockPos, [BlockId; 2]),
        cause: Cause,
        first: usize,
        changing: &Changing,
    ) {
        self.notes.say(first..self.records.len());
        if self.notes.watches(pos) {
            let outcome = outcome(ctx, bodies, pos, states, changing);
            let [from, _] = states;
            self.notes
                .add(Note::new(ctx.registry, (pos, from), cause, outcome));
        }
    }

    /// What came of the push of the block `mover`, at `pos`.
    pub(super) fn note_push(
        &mut self,
        registry: &BlockRegistry,
        pos: BlockPos,
        mover: Option<BlockId>,
        outcome: Outcome,
    ) {
        if let Some(mover) = mover.filter(|_| self.notes.watches(pos)) {
            self.notes
                .add(Note::new(registry, (pos, mover), Cause::Push, outcome));
        }
    }

    /// Once the frame has settled at the tick `now`: hands over to `trace` what it noted, with the
    /// changes no mechanism said and the blocks stopped in a chain without end.
    pub(in crate::edit) fn tell_trace(
        &mut self,
        ctx: &FlowContext<'_>,
        responses: &mut ResponseUpdates,
        trace: &mut MechanismTrace,
    ) {
        // Taken whoever watches: else those of long ago would be said to the next who does.
        let ended = responses.take_ended();
        if !self.notes.is_on() {
            return;
        }
        for pos in ended {
            if let Some(block) = ctx.world.block(pos).filter(|_| self.notes.watches(pos)) {
                let note = Note::new(ctx.registry, (pos, block), Cause::Chain, Outcome::Ended);
                self.notes.add(note);
            }
        }
        for (index, record) in self.records.iter().enumerate() {
            let is_said = self.signalled.records.contains(&index)
                || self.answered.is_fluid_alone(index)
                || self.notes.says(index);
            // A block of several cells is said once, by its first.
            let is_first = first_part(ctx.registry, record.block, record.pos).0 == record.pos;
            if is_said || !is_first || !self.notes.watches(record.pos) {
                continue;
            }
            let here = (record.pos, record.block);
            let became = Outcome::Became(record.block);
            self.notes
                .add(Note::new(ctx.registry, here, Cause::Other, became));
        }
        trace.take(&mut self.notes, ctx.now);
    }
}
