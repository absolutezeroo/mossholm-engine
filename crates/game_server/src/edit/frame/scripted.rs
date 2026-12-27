//! A block set by a mod's script (ADR 0050): judged as what the world would take of a player's,
//! but for the reach and the items, then a change of the frame like any other. So is the state of a block
//! that works alone.

use game_sim::stands_at;
use game_voxel::{Aabb, BlockId, BlockPos};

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
    #[error("a block of several cells cannot be set or replaced")]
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
}

impl FrameEdits {
    /// Sets the block of `pos` to `to`, taking what is there away. No collapse follows
    /// (ADR 0045: only a player's break brings one), and no event of a script.
    pub(crate) fn set_block(
        &mut self,
        ctx: &mut FlowContext<'_>,
        bodies: &[Aabb],
        pos: BlockPos,
        to: BlockId,
    ) -> Result<(), NotSet> {
        if self.not_saving {
            return Err(NotSet::NotSaving);
        }
        if !pos.is_in_world() {
            return Err(NotSet::OutOfWorld);
        }
        let cell = ctx.world.cell(pos).ok_or(NotSet::NotLoaded)?;
        if cell.is_mixed() {
            return Err(NotSet::Mixed);
        }
        let from = cell.first;
        if from == to {
            return Ok(());
        }
        let several = |id| ctx.registry.other_parts(id, pos).next().is_some();
        if several(from) || several(to) {
            return Err(NotSet::SeveralCells);
        }
        if ctx.registry.fluid(to).is_some() {
            return Err(NotSet::Fluid);
        }
        if to != BlockId::AIR && stands_at(ctx.world, ctx.registry, to, pos) != Ok(true) {
            return Err(NotSet::WouldNotStand);
        }
        match self.change(ctx, bodies, pos, from, to) {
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

    const FILES: [(&str, &str); 6] = [
        ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
        ("cube.ron", "(color: (1, 1, 1))"),
        (
            "lamp.ron",
            "(color: (1, 1, 1), properties: { \"lit\": bool }, default: { \"lit\": \"false\" })",
        ),
        ("flow.ron", FLOW),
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
        let to = if name == "air" {
            BlockId::AIR
        } else {
            game.id(name)
        };
        let mut ctx = FlowContext {
            world: &mut game.world,
            registry: &game.registry,
            residency: &mut game.residency,
            caps: game.caps,
            messages: &mut game.messages,
            now: game.now,
        };
        frame.set_block(&mut ctx, bodies, pos, to)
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
