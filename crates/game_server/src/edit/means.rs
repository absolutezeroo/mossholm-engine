//! What an edit is made with and what that costs, on the two sides of the one step that changes the world,
//! [`FrameEdits::request`].
//!
//! [`Means::read`] comes before it and changes nothing: the tool at work, the rule a press follows, the block
//! placed, what the item in hand becomes, and whether its player may pay. All of it is read then because the
//! edit takes it away: a break ends the mining that says what worked, a block worked is another one after.
//!
//! [`Means::pay`] comes after it, for an edit that was made alone. The world is changed by then, and each cell
//! kept for the journal: nothing here refuses, nor puts anything back. It takes out of the player's counts what
//! the edit cost, and notes on the frame what the next systems do with it (`inventory`: wear the tool, take the
//! stack, give what comes out of the blocks gone).

use bevy::prelude::*;
use game_content::blocks::Way;
use game_content::items::ItemRegistry;
use game_content::recipes::Work;
use game_protocol::{Edit, SoundName};
use game_sim::{Applied, Tick, exchanged, goes_on};
use game_voxel::{BlockId, BlockRegistry, ItemTypeId};

use super::check::{REACH_SLACK, broken, within_reach, worked};
use super::stock::{Purse, Spent};
use super::{Breaker, EditContext, EditLimiter, Editor, FrameEdits};
use crate::world::{BlockData, BlockDataLimits, ChunkSaves};
use game_persistence::RealmId;

/// What an edit is made with, as things were before it.
pub(super) struct Means<'a> {
    edit: Edit,
    /// The tool whose work a break is.
    at_work: Option<ItemTypeId>,
    /// The rule that a press follows when it works its block with what is in hand.
    work: Option<&'a Work>,
    /// The block a placement puts down.
    places: Option<BlockId>,
    /// What the item in hand becomes by the fluid it takes or pours, and what is heard then.
    exchange: Option<(ItemTypeId, Option<&'a str>)>,
    /// What keeps its player from making it, whatever the blocks say.
    unmet: Option<Unmet>,
}

/// What an edit asks of its player, and of what is in hand, that is not so.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Unmet {
    /// They hold no such block, or not as many as it takes.
    NotHeld,
    /// They have no room for what the item in hand becomes.
    NoRoom,
    /// The item in hand goes on other blocks.
    WrongGround,
}

/// What an edit is paid from, and what keeps that.
pub(super) struct Paying<'a, 'w, 's> {
    pub purse: &'a mut Purse<'w, 's>,
    pub items: Option<&'a ItemRegistry>,
    pub block_data: Option<&'a mut BlockData>,
    pub saves: &'a mut ChunkSaves,
    /// The realm the edit was made in.
    pub realm: RealmId,
    pub now: Tick,
}

impl<'a> Means<'a> {
    /// What `edit` would be made with by `player`, its `editor` holding what it has in hand. `room`: the data
    /// that blocks keep, and how much they may; without it, no block is placed with some. Where a placement would stand is
    /// looked at here, and told only once its reach is checked.
    pub(super) fn read(
        ctx: &EditContext<'a>,
        edit: Edit,
        (player, editor): (Option<Entity>, Option<Editor>),
        limiter: &EditLimiter,
        (purse, items): (&Purse<'_, '_>, Option<&ItemRegistry>),
        room: Option<(&BlockData, &BlockDataLimits)>,
    ) -> Self {
        let at_work = broken(ctx, edit).and_then(|(cell, block)| {
            let tool = limiter.tool_at_work(ctx.registry, edit.targeted(), cell, block);
            // Its last use may have gone to something else since.
            tool.filter(|&tool| purse.has_tool(player, tool))
        });
        let work = worked(ctx, edit, editor).map(|(work, _)| work);
        let places = match edit {
            Edit::Place { block, .. } => Some(block),
            _ => None,
        };
        let hand = editor.and_then(|editor| editor.hand);
        let exchange = (ctx.worked.zip(hand)).and_then(|hand| exchanged(ctx.registry, edit, hand));
        let holds = places.is_none_or(|block| {
            purse.holds(player, block)
                && (purse.carried_len(player, block))
                    .is_none_or(|bytes| room.is_some_and(|room| data_fits(room, edit, bytes)))
        });
        let on = places
            .and_then(|block| purse.asking(player, block))
            .and_then(|asks| Some(items?.get(asks.kind)?.placing.on.as_slice()));
        // Past the reach it is refused for that, whatever is there: nothing is looked for.
        let near = |editor: Editor| {
            within_reach(
                editor.eyes(),
                edit.targeted(),
                editor.body.reach + REACH_SLACK,
            )
        };
        let fits = on.is_none_or(|on| {
            !editor.is_some_and(near) || goes_on(ctx.world, ctx.registry, edit, ctx.players, on)
        });
        let unmet = if !holds {
            Some(Unmet::NotHeld)
        } else if !exchange.is_none_or(|(becomes, _)| purse.has_room(player, becomes)) {
            Some(Unmet::NoRoom)
        } else {
            (!fits).then_some(Unmet::WrongGround)
        };
        Self {
            edit,
            at_work,
            work,
            places,
            exchange,
            unmet,
        }
    }

    /// What [`FrameEdits::request`] refuses it for, once the world has nothing against it.
    pub(super) fn unmet(&self) -> Option<Unmet> {
        self.unmet
    }

    /// Whether it is a press that works its block.
    pub(super) fn works(&self) -> bool {
        self.work.is_some()
    }

    /// The edit was made, as `applied`, by the player `by`: what went is noted, then what it cost is taken.
    pub(super) fn pay(
        self,
        frame: &mut FrameEdits,
        registry: &BlockRegistry,
        applied: &Applied,
        by: (Entity, Editor),
        with: &mut Paying<'_, '_, '_>,
    ) {
        match self.edit {
            Edit::Break { .. } | Edit::BreakPart { .. } => {
                self.pay_break(frame, registry, applied, by, with);
            }
            Edit::Place { .. } | Edit::Interact { .. } | Edit::Scoop { .. } | Edit::Pour { .. } => {
                self.pay_work(frame, applied, by, with);
                self.pay_exchange(frame, registry, applied, by.0, with);
                self.pay_placement(frame, registry, applied, by.0, with);
            }
        }
    }

    /// The tool that did the work is worn by it, once its blocks are journaled.
    fn pay_break(
        &self,
        frame: &mut FrameEdits,
        registry: &BlockRegistry,
        applied: &Applied,
        (player, editor): (Entity, Editor),
        with: &mut Paying<'_, '_, '_>,
    ) {
        let by = Breaker {
            player,
            tool: self.at_work,
            at_once: editor.breaks_at_once,
        };
        for change in applied.cells() {
            let cells = [change.old, change.new];
            frame.went(registry, change.pos, cells, Way::Broken, Some(by));
        }
        if let Some(kind) = self.at_work
            && !with.purse.rules(player).free_items
        {
            frame.used_tool(player, kind);
            with.purse.mined(player, kind, with.items);
        }
    }

    /// What comes out of a block worked waits for that to be paid (`take_placed`).
    fn pay_work(
        &self,
        frame: &mut FrameEdits,
        applied: &Applied,
        (player, editor): (Entity, Editor),
        with: &mut Paying<'_, '_, '_>,
    ) {
        if let Some(work) = self.work
            && let Some(items) = with.items
            && let Some(hand) = editor.hand
        {
            let block = (applied.pos, applied.old.first);
            let kept = (with.now, &mut *with.saves);
            let cost = with.purse.work((player, hand), work, block, items, kept);
            if let Some(cost) = cost {
                frame.worked_block(cost);
            }
        }
    }

    fn pay_exchange(
        &self,
        frame: &mut FrameEdits,
        registry: &BlockRegistry,
        applied: &Applied,
        player: Entity,
        with: &mut Paying<'_, '_, '_>,
    ) {
        let Some((becomes, sound)) = self.exchange else {
            return;
        };
        for change in applied.cells() {
            let cells = [change.old, change.new];
            frame.went(registry, change.pos, cells, Way::Washed, None);
        }
        if let Some(sound) = sound.and_then(SoundName::new) {
            frame.heard_at(sound, applied.pos);
        }
        let (taken, poured) = (applied.old_fluid, applied.new_fluid);
        let fluid = if poured == BlockId::AIR {
            taken
        } else {
            poured
        };
        let cost = with.items.and_then(|items| {
            let cell = (applied.pos, fluid);
            with.purse.exchange(player, becomes, cell, items)
        });
        if let Some(cost) = cost {
            frame.worked_block(cost);
        }
    }

    fn pay_placement(
        &self,
        frame: &mut FrameEdits,
        registry: &BlockRegistry,
        applied: &Applied,
        player: Entity,
        with: &mut Paying<'_, '_, '_>,
    ) {
        let Some(block) = self.places else {
            return;
        };
        match with.purse.spend(player, block) {
            Spent::Free => {}
            Spent::Plain => frame.placed_block(player, block, false),
            Spent::Hand => frame.placed_block(player, block, true),
            Spent::Held(data) => {
                frame.placed_block(player, block, true);
                if let Some(table) = with.block_data.as_deref_mut()
                    && let Some(kind) = registry.block_type(block)
                {
                    // What came before is followed first: the cell may have lost a block this frame.
                    let mut saves = with.saves.of_mut(with.realm);
                    frame.follow_block_data(table, registry, &mut saves);
                    table.set(applied.pos, kind, Some(data), &mut saves);
                }
            }
        }
    }
}

/// Whether the blocks of the chunks a placement of `edit` may land in have room for `bytes`
/// more of data.
fn data_fits((data, limits): (&BlockData, &BlockDataLimits), edit: Edit, bytes: usize) -> bool {
    let Edit::Place { against, face, .. } = edit else {
        return false;
    };
    bytes <= limits.block_bytes
        && [against, face.neighbor(against)].into_iter().all(|pos| {
            let chunk = pos.chunk();
            data.chunk_bytes(chunk).saturating_add(bytes) <= limits.chunk_bytes
        })
}
