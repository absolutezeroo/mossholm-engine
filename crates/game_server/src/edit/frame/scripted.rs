//! A block set by a mod's script (ADR 0050): judged as what the world would take of a player's,
//! but for the reach and the items, then a change of the frame like any other. So is the state of a block
//! that works alone.

use std::collections::BTreeSet;

use game_sim::{EditError, all_stand, change_whole, writes_obstruct};
use game_voxel::{Aabb, BlockId, BlockPos, Cell, ChunkPos};

use super::FlowContext;
use super::scheduled::Changing;
use crate::edit::FrameEdits;

/// Why a script's block was not set.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub(crate) enum NotSet {
    #[error("the world is not being saved")]
    NotSaving,
    #[error("the cell is past the world's edge")]
    OutOfWorld,
    #[error("the cell is not loaded")]
    NotLoaded,
    #[error("the cell holds two blocks")]
    Mixed,
    /// The cell does not hold what it was to hold, but this.
    #[error("the cell holds another block")]
    Holds(BlockId),
    #[error("a block of several cells only changes to a state of its own in the same cells")]
    SeveralCells,
    #[error("a fluid cannot be set")]
    Fluid,
    #[error("the block would not stand there")]
    WouldNotStand,
    /// Said of both, as the change does not tell them apart.
    #[error("a player is in the way, or there is no room among the modified chunks")]
    NoRoom,
    #[error("the block could not be changed")]
    Refused,
    #[error("a cell is set twice")]
    SetTwice,
}

/// A set of a block that was judged, to be made.
struct Judged {
    pos: BlockPos,
    from: BlockId,
    to: BlockId,
    writes: Vec<(BlockPos, Cell)>,
}

impl FrameEdits {
    /// Sets the block of `pos` to `to`, taking what is there away; with `was`, only if that is what is
    /// there. A block of several cells changes whole, whichever of its parts `pos` holds or `to` and `was`
    /// name. No collapse follows (ADR 0045: only a player's break brings one), and no event of a script.
    pub(crate) fn set_block(
        &mut self,
        ctx: &mut FlowContext<'_>,
        bodies: &[Aabb],
        pos: BlockPos,
        (was, to): (Option<BlockId>, BlockId),
    ) -> Result<(), NotSet> {
        let Some(judged) = self.judge_set(ctx, pos, (was, to))? else {
            return Ok(());
        };
        if all_stand(ctx.world, ctx.registry, &judged.writes) != Ok(true) {
            return Err(NotSet::WouldNotStand);
        }
        self.make_set(ctx, bodies, &judged)
    }

    /// Sets every block of `sets`, as [`Self::set_block`] sets one, or none; which of them is
    /// refused, and why. Each is judged on the world as it is before the first, a cell is set
    /// once, and whether the blocks stand is judged with all of them there: one may stand on
    /// another of them.
    pub(crate) fn set_blocks(
        &mut self,
        ctx: &mut FlowContext<'_>,
        bodies: &[Aabb],
        sets: &[(BlockPos, (Option<BlockId>, BlockId))],
    ) -> Result<(), (usize, NotSet)> {
        let (mut named, mut taken) = (BTreeSet::new(), BTreeSet::new());
        let mut judged = Vec::with_capacity(sets.len());
        let mut writes = Vec::new();
        for (index, &(pos, asked)) in sets.iter().enumerate() {
            if !named.insert(pos) {
                return Err((index, NotSet::SetTwice));
            }
            let Some(set) = (self.judge_set(ctx, pos, asked)).map_err(|why| (index, why))? else {
                continue;
            };
            // Two of a block of several cells would each write the whole of it.
            if !set.writes.iter().all(|&(at, _)| taken.insert(at)) {
                return Err((index, NotSet::SetTwice));
            }
            writes.extend_from_slice(&set.writes);
            judged.push((index, set));
        }
        let Some(&(first, _)) = judged.first() else {
            return Ok(());
        };
        if all_stand(ctx.world, ctx.registry, &writes) != Ok(true) {
            return Err((first, NotSet::WouldNotStand));
        }
        // What making one could still refuse, asked of all of them before any is made.
        let chunks: BTreeSet<ChunkPos> = writes.iter().map(|(at, _)| at.chunk()).collect();
        if writes_obstruct(ctx.world, ctx.registry, &writes, bodies)
            || !(ctx.residency).admits_flows(chunks.iter().copied(), ctx.caps)
        {
            return Err((first, NotSet::NoRoom));
        }
        if (chunks.iter()).any(|&chunk| ctx.messages.revision(chunk).is_none()) {
            return Err((first, NotSet::Refused));
        }
        for (index, set) in &judged {
            (self.make_set(ctx, bodies, set)).map_err(|why| (*index, why))?;
        }
        Ok(())
    }

    /// The cells a set of `pos` would write, `None` if the cell already holds it, or why it is
    /// refused; all but what is judged of cells together: whether what is written stands,
    /// whether a player is in the way and the room among the modified chunks.
    fn judge_set(
        &self,
        ctx: &FlowContext<'_>,
        pos: BlockPos,
        (was, to): (Option<BlockId>, BlockId),
    ) -> Result<Option<Judged>, NotSet> {
        if self.not_saving {
            return Err(NotSet::NotSaving);
        }
        if !ctx.world.holds(pos) {
            return Err(NotSet::OutOfWorld);
        }
        let cell = ctx.world.cell(pos).ok_or(NotSet::NotLoaded)?;
        if cell.is_mixed() {
            return Err(NotSet::Mixed);
        }
        let from = cell.first;
        let registry = ctx.registry;
        let is = |one, other| registry.canonical(one) == registry.canonical(other);
        // The part that is in this cell, of a block whose any part is named.
        let part = registry.part_of(from);
        let here = |id| {
            part.and_then(|part| registry.as_part(id, part))
                .unwrap_or(id)
        };
        if was.is_some_and(|was| !is(here(was), from)) {
            return Err(NotSet::Holds(from));
        }
        let to = here(to);
        if is(from, to) {
            return Ok(None);
        }
        let several = registry.is_part(from) || registry.is_part(to);
        if several && registry.block_type(from) != registry.block_type(to) {
            return Err(NotSet::SeveralCells);
        }
        if registry.fluid(to).is_some() {
            return Err(NotSet::Fluid);
        }
        let writes = change_whole(ctx.world, registry, pos, from, to).map_err(|why| match why {
            EditError::NotLoaded(_) => NotSet::NotLoaded,
            // Its other cells would not be where they are.
            EditError::NotInteractive => NotSet::SeveralCells,
            _ => NotSet::Refused,
        })?;
        Ok(Some(Judged {
            pos,
            from,
            to,
            writes,
        }))
    }

    fn make_set(
        &mut self,
        ctx: &mut FlowContext<'_>,
        bodies: &[Aabb],
        set: &Judged,
    ) -> Result<(), NotSet> {
        match self.change(ctx, bodies, set.pos, set.from, set.to) {
            Changing::Made(_) => Ok(()),
            Changing::Later => Err(NotSet::NoRoom),
            Changing::Gone | Changing::NotCached => Err(NotSet::Refused),
        }
    }

    /// Turns the block of a cell into another state of its own, if it is still the one named there and alone:
    /// what the work done in it asks for. Nothing otherwise, nor while a player is in the way: whoever asked
    /// sees that it was not done.
    pub(crate) fn turn_block(
        &mut self,
        ctx: &mut FlowContext<'_>,
        bodies: &[Aabb],
        (pos, from, to): (BlockPos, BlockId, BlockId),
    ) {
        let same = ctx.registry.block_type(from).is_some()
            && ctx.registry.block_type(from) == ctx.registry.block_type(to);
        let there =
            (ctx.world.cell(pos)).is_some_and(|cell| !cell.is_mixed() && cell.first == from);
        if same && there && from != to && !self.not_saving {
            // Done or not, the block says so itself.
            let _ = self.change_by_time(ctx, bodies, pos, from, to);
        }
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::{ChunkPos, ChunkStorage};

    use super::*;
    use crate::edit::test_game::{FLOW, Game, at, body};

    const FILES: [(&str, &str); 7] = [
        ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
        ("cube.ron", "(color: (1, 1, 1))"),
        (
            "lamp.ron",
            "(color: (1, 1, 1), properties: { \"lit\": bool }, default: { \"lit\": \"false\" })",
        ),
        ("flow.ron", FLOW),
        (
            // Two cells, one above the other.
            "gate.ron",
            "(color: (2, 2, 2), properties: { \"lit\": bool, \"side\": enum([\"a\", \"b\"]) },
              components: [multi_cell(cells: [(0, 1, 0)])])",
        ),
        (
            "hung.ron",
            "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
        ),
        (
            "tall.ron",
            "(color: (2, 2, 2), components: [multi_cell(cells: [(0, 1, 0)])])",
        ),
    ];

    fn world() -> Game {
        let mut game = Game::of(&FILES);
        game.load(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        game.set(at(4, 4, 4), "cube");
        game
    }

    fn set(
        game: &mut Game,
        frame: &mut FrameEdits,
        bodies: &[Aabb],
        pos: BlockPos,
        name: &str,
    ) -> Result<(), NotSet> {
        set_if(game, frame, bodies, pos, (None, name))
    }

    /// As [`set`], when the cell holds the first of the two names.
    fn set_if(
        game: &mut Game,
        frame: &mut FrameEdits,
        bodies: &[Aabb],
        pos: BlockPos,
        (was, name): (Option<&str>, &str),
    ) -> Result<(), NotSet> {
        let id = |name| match name {
            "air" => BlockId::AIR,
            name => game.id(name),
        };
        let states = (was.map(id), id(name));
        let mut ctx = FlowContext {
            world: &mut game.world,
            registry: &game.registry,
            residency: &mut game.residency,
            caps: game.caps,
            messages: &mut game.messages,
            now: game.now,
        };
        frame.set_block(&mut ctx, bodies, pos, states)
    }

    #[test]
    fn a_block_is_set_and_taken_away() {
        let mut game = world();
        let mut frame = FrameEdits::default();
        let pos = at(4, 5, 4);
        assert_eq!(set(&mut game, &mut frame, &[], pos, "cube"), Ok(()));
        assert_eq!(game.name(pos), "cube");
        // What is already there is no change.
        assert_eq!(set(&mut game, &mut frame, &[], pos, "cube"), Ok(()));
        assert_eq!(set(&mut game, &mut frame, &[], pos, "air"), Ok(()));
        assert_eq!(game.world.block(pos), Some(BlockId::AIR));
    }

    #[test]
    fn what_the_world_cannot_take_is_refused_and_changes_nothing() {
        let mut game = world();
        let pos = at(4, 5, 4);
        let refused = |game: &mut Game, pos, name: &str, bodies: &[Aabb]| {
            let mut frame = FrameEdits::default();
            let why = set(game, &mut frame, bodies, pos, name).expect_err("refused");
            assert!(!frame.has_changes(), "{why:?}");
            why
        };
        assert_eq!(
            refused(&mut game, at(i32::MAX, 0, 0), "cube", &[]),
            NotSet::OutOfWorld
        );
        assert_eq!(
            refused(&mut game, at(400, 5, 4), "cube", &[]),
            NotSet::NotLoaded
        );
        assert_eq!(refused(&mut game, pos, "flow", &[]), NotSet::Fluid);
        assert_eq!(refused(&mut game, pos, "tall", &[]), NotSet::SeveralCells);
        assert_eq!(
            refused(&mut game, at(8, 8, 8), "hung", &[]),
            NotSet::WouldNotStand
        );
        assert_eq!(
            refused(&mut game, pos, "cube", &[body(pos)]),
            NotSet::NoRoom
        );
        let mut frame = FrameEdits::new(true);
        assert_eq!(
            set(&mut game, &mut frame, &[], pos, "cube"),
            Err(NotSet::NotSaving)
        );
        assert_eq!(game.world.block(pos), Some(BlockId::AIR));
    }

    #[test]
    fn a_block_is_set_only_where_what_was_to_be_there_is() {
        let mut game = world();
        let mut frame = FrameEdits::default();
        let pos = at(4, 5, 4);
        let cube = game.id("cube");
        let mut set =
            |game: &mut Game, was, to| set_if(game, &mut frame, &[], pos, (Some(was), to));
        // An empty cell holds air, as a script reads it.
        assert_eq!(set(&mut game, "air", "cube"), Ok(()));
        assert_eq!(set(&mut game, "air", "cube"), Err(NotSet::Holds(cube)));
        assert_eq!(set(&mut game, "air", "air"), Err(NotSet::Holds(cube)));
        assert_eq!(game.name(pos), "cube");
        assert_eq!(set(&mut game, "cube", "air"), Ok(()));
        let empty = Err(NotSet::Holds(BlockId::AIR));
        assert_eq!(set(&mut game, "cube", "air"), empty);
    }

    /// Whichever cell is named, and whichever part the names are of.
    #[test]
    fn a_block_of_several_cells_changes_whole_or_not_at_all() {
        let mut game = world();
        let (below, above) = (at(4, 5, 4), at(4, 6, 4));
        let state = |game: &Game, lit: bool, part| {
            let first = game.id(&format!("gate[lit={lit},side=a]"));
            game.registry.as_part(first, part).unwrap()
        };
        let holds = |game: &Game, lit| {
            [below, above].map(|pos| game.world.block(pos))
                == [0, 1].map(|part| Some(state(game, lit, part)))
        };
        for (pos, part) in [(below, 0), (above, 1)] {
            let block = state(&game, false, part);
            game.world.set_block(pos, block).unwrap();
        }
        let mut frame = FrameEdits::default();
        let mut set = |game: &mut Game, pos, names| set_if(game, &mut frame, &[], pos, names);
        assert_eq!(set(&mut game, above, (None, "gate[lit=true]")), Ok(()));
        assert!(holds(&game, true));
        let was = Some("gate[lit=true]");
        assert_eq!(set(&mut game, below, (was, "gate[lit=false]")), Ok(()));
        assert!(holds(&game, false));
        let there = NotSet::Holds(state(&game, false, 1));
        let again = set(&mut game, above, (was, "gate[lit=true]"));
        assert_eq!(again, Err(there));
        // Another block is not a state of it.
        let several = Err(NotSet::SeveralCells);
        assert_eq!(set(&mut game, above, (None, "cube")), several);
        assert_eq!(set(&mut game, below, (None, "air")), several);
        assert!(holds(&game, false));
        // A part is gone: the rest is on its way out.
        game.set(above, "cube");
        let left = set(&mut game, below, (None, "gate[lit=true]"));
        assert_eq!(left, Err(NotSet::Refused));
    }

    /// What stops one of its cells stops the block, and neither is written.
    #[test]
    fn a_block_of_several_cells_is_left_whole_when_one_cannot_change() {
        let mut game = world();
        let off = |game: &Game, part| {
            let first = game.id("gate[lit=false]");
            game.registry.as_part(first, part).unwrap()
        };
        let refused = |game: &mut Game, pos, bodies: &[Aabb]| {
            let mut frame = FrameEdits::default();
            let why = set(game, &mut frame, bodies, pos, "gate[lit=true]").expect_err("refused");
            assert!(!frame.has_changes(), "{why:?}");
            why
        };
        let (below, above) = (at(4, 5, 4), at(4, 6, 4));
        for (pos, part) in [(below, 0), (above, 1)] {
            let block = off(&game, part);
            game.world.set_block(pos, block).unwrap();
        }
        // A player in the cell that is not named.
        assert_eq!(refused(&mut game, below, &[body(above)]), NotSet::NoRoom);
        // Its other cell is in the chunk above, which is not loaded.
        let top = at(4, 31, 4);
        let block = off(&game, 0);
        game.world.set_block(top, block).unwrap();
        assert_eq!(refused(&mut game, top, &[]), NotSet::NotLoaded);
        for (pos, part) in [(below, 0), (above, 1), (top, 0)] {
            assert_eq!(game.world.block(pos), Some(off(&game, part)));
        }
    }

    /// A block turns into a state of its own alone, and only while it is the one that was seen.
    #[test]
    fn a_block_is_turned_into_a_state_of_its_own() {
        let mut game = world();
        let pos = at(4, 5, 4);
        let (off, on) = (game.id("lamp[lit=false]"), game.id("lamp[lit=true]"));
        let cube = game.id("cube");
        game.world.set_block(pos, off);
        let turn = |game: &mut Game, from, to| {
            let mut frame = FrameEdits::default();
            let mut ctx = FlowContext {
                world: &mut game.world,
                registry: &game.registry,
                residency: &mut game.residency,
                caps: game.caps,
                messages: &mut game.messages,
                now: game.now,
            };
            frame.turn_block(&mut ctx, &[], (pos, from, to));
            game.world.block(pos)
        };
        assert_eq!(turn(&mut game, off, cube), Some(off), "another type");
        assert_eq!(turn(&mut game, on, off), Some(off), "not the one there");
        assert_eq!(turn(&mut game, off, on), Some(on));
        assert_eq!(turn(&mut game, cube, off), Some(on));
        game.world.set_block(pos, BlockId::AIR);
        assert_eq!(turn(&mut game, on, off), Some(BlockId::AIR), "gone");
    }
}
