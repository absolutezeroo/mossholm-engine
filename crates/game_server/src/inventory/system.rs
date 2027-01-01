//! The one item system (INV-23): every change to a stack goes through here, checked against the
//! inventory as the server holds it, applied to it, and recorded as the `ItemOp` of the tick's
//! batch.

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::improvements::NotImproved;
use game_content::items::{ItemRegistry, ItemType, Placing, mended};
use game_content::recipes::{Recipe, RecipeTable};
use game_persistence::{ItemOp, ItemOwner, ItemSlot, ModWrite, Stack as SavedStack};
use game_protocol::{FIRST_GRID_SLOT, ItemId, PlayerId, SlotAction};
use game_sim::{Blocks, Items, LyingBody, Recipes};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ItemTypeId};

use super::actions::{self, Anywhere, Made, OpenScreen, Other, Planned, Rejected, Rules, Sides};
use super::bettered::{Better, Bettered, ItemsBettered};
use super::broken::ItemsBroken;
use super::chances::{Chances, Drawn};
use super::improved::{improved, kept, why_not, without};
use super::inside::{self, Of};
use super::lying::{Ground, Handled, LyingChange};
use super::moves::{self, Holder, SlotChange};
use super::opened;
use super::worn::{WornChange, worn_changes};
use super::{
    Betters, HeldStack, Holders, Improves, Inventory, InventoryLimits, ItemIds, SelectedSlot,
    StackData, Takes, WornItems,
};
use crate::edit::{
    AskingHand, AskingStack, BlockStock, Carried, FrameEdits, Gives, HandStock, InUse, OwedUses,
    RoomStock, ToolStock, UseStock, WorkCost, Worked,
};
use crate::loot::WHOLE;
use crate::mechanisms::BlocksKeeping;
use crate::session::SessionPlayer;
use crate::world::ChunkSaves;

/// Why an operation did nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Refused {
    /// The world saves nothing now (halted, or its database behind).
    NotSaving,
    /// The entity holds no inventory: not a player, or gone (INV-27).
    NoInventory,
    /// Every slot is taken.
    Full,
    /// No id left for a new stack: the database reserved no new block.
    NoIds,
}

/// Why nothing was mended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NotMended {
    /// The world saves nothing now (halted, or its database behind).
    NotSaving,
    /// The entity holds no inventory: not a player, or gone (INV-27).
    NoInventory,
    /// The slot is empty.
    Nothing,
    /// What it holds takes any number of uses.
    NeverWears,
    /// It has all its uses.
    Whole,
}

impl NotMended {
    /// In words, for a script.
    pub(crate) fn why(self) -> &'static str {
        match self {
            Self::NotSaving => "the world saves nothing now",
            Self::NoInventory => "the player is gone",
            Self::Nothing => "the slot is empty",
            Self::NeverWears => "it never wears",
            Self::Whole => "it has all its uses",
        }
    }
}

/// Why a stack was not improved.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NotBettered {
    /// The world saves nothing now (halted, or its database behind).
    NotSaving,
    /// The entity holds no inventory: not a player, or gone (INV-27).
    NoInventory,
    /// The slot is empty.
    Nothing,
    /// It carries as many bytes of data as a stack may.
    TooLarge,
    /// It has none of this improvement to take away.
    HasNot,
    /// The packs do not let it.
    Not(NotImproved),
}

impl NotBettered {
    /// In words, for a script.
    pub(crate) fn why(self) -> &'static str {
        match self {
            Self::NotSaving => "the world saves nothing now",
            Self::NoInventory => "the player is gone",
            Self::Nothing => "the slot is empty",
            Self::TooLarge => "more data than a stack carries",
            Self::HasNot => "it has no such improvement",
            Self::Not(why) => why_not(why),
        }
    }
}

/// What an action did.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Acted {
    /// Stacks are elsewhere.
    Moved,
    /// This lies in the world now.
    Threw(Handled),
    /// A recipe was made.
    Made(Made),
    /// The player holds that hotbar slot now.
    Selected(u16),
}

/// The container a player has open, as an action may change it.
pub(super) struct OpenContainer<'a> {
    /// The screen session that shows it.
    pub(super) session: u16,
    /// Its cell, or the stack that it is the inside of.
    pub(super) owner: ItemOwner,
    /// The slots its screen counts.
    pub(super) slots: u16,
    pub(super) inventory: &'a mut Inventory,
    /// What its slots take, where the screen does not say it.
    pub(super) takes: Option<&'a Takes>,
    /// The most one of its slots holds, inside a stack.
    pub(super) per_slot: Option<u16>,
}

/// The same, as an action is judged before it is done.
#[derive(Clone, Copy)]
pub(super) struct Shown<'a> {
    pub(super) session: u16,
    pub(super) owner: ItemOwner,
    pub(super) slots: u16,
    pub(super) inventory: &'a Inventory,
    pub(super) takes: Option<&'a Takes>,
    pub(super) per_slot: Option<u16>,
}

impl OpenContainer<'_> {
    fn shown(&self) -> Shown<'_> {
        Shown {
            session: self.session,
            owner: self.owner,
            slots: self.slots,
            inventory: self.inventory,
            takes: self.takes,
            per_slot: self.per_slot,
        }
    }
}

impl<'a> Shown<'a> {
    /// As actions go by it, on a screen whose slots take what `screen` says.
    fn judged(self, screen: &'a OpenScreen) -> Other<'a> {
        Other {
            takes: self.takes.unwrap_or(&screen.takes),
            session: self.session,
            inventory: self.inventory,
            owner: self.owner,
            slots: self.slots,
            per_slot: self.per_slot,
        }
    }
}

/// What an action would change, that others may refuse.
pub(super) struct WouldMove {
    pub(super) player: PlayerId,
    /// In the slots of the container open.
    pub(super) slots: Vec<SlotChange>,
    /// In what the player wears.
    pub(super) worn: Vec<WornChange>,
    /// How often a recipe would be made: 0 for an action that makes none.
    pub(super) times: u16,
    /// What would be thrown: the slot of the player's inventory it leaves, if it is one, its item and how many.
    pub(super) thrown: Option<(Option<u16>, String, u16)>,
}

const NOT_SAVING: &str = "the world is not being saved";
const NO_ROOM: &str = "no room for what it leaves";
const NO_ID: &str = "no id for what it leaves";

/// A container as whoever asks for an item and a count changes it.
pub(crate) struct ContainerSlots<'a> {
    pub(crate) cell: BlockPos,
    /// The slots its screen counts.
    pub(crate) slots: u16,
    pub(crate) inventory: &'a mut Inventory,
    /// What each of them takes.
    pub(crate) takes: Takes,
}

/// Changes worked out on copies of what is held, not yet made: [`ItemSystem::commit`] makes all of
/// them in the tick's batch, and dropping them makes none. What one asks of them sees what was
/// asked before it.
#[derive(Default)]
pub(crate) struct Changes {
    pub(super) ops: Vec<ItemOp>,
    pub(super) players: BTreeMap<Entity, Inventory>,
    containers: BTreeMap<BlockPos, Inventory>,
    /// What lies in a chunk, and what becomes of the stacks seen lying there.
    pub(super) ground: BTreeMap<ChunkPos, Inventory>,
    pub(super) lying: Vec<LyingChange>,
    /// The stacks it improves and mends, for the scripts to hear.
    bettered: Vec<Bettered>,
    /// Whether what is asked from now on is told to none.
    quiet: bool,
}

impl Changes {
    /// Whether what is asked from now on is told to no script: it follows from what one was told.
    pub(crate) fn quietly(&mut self, quiet: bool) {
        self.quiet = quiet;
    }

    fn better(&mut self, one: Bettered) {
        if !self.quiet {
            self.bettered.push(one);
        }
    }

    /// The copy of the container of `cell` to work on, `held` being what it holds if this is the
    /// first asked of it: [`Self::put_container`] once it is as asked.
    pub(crate) fn lend_container(&mut self, cell: BlockPos, held: &Inventory) -> Inventory {
        (self.containers.remove(&cell)).unwrap_or_else(|| held.clone())
    }

    /// Keeps the copy of the container of `cell` as it was left.
    pub(crate) fn put_container(&mut self, cell: BlockPos, copy: Inventory) {
        self.containers.insert(cell, copy);
    }

    /// Where the operations worked out from now on begin, for [`Self::data_bytes_since`].
    pub(crate) fn mark(&self) -> usize {
        self.ops.len()
    }

    /// The bytes of data the operations from `mark` on write.
    pub(crate) fn data_bytes_since(&self, mark: usize) -> usize {
        (self.ops.iter().skip(mark))
            .map(|op| match op {
                ItemOp::SetData {
                    data: Some(data), ..
                } => data.len(),
                _ => 0,
            })
            .sum()
    }

    /// The containers these change, each as it is to be.
    pub(crate) fn take_containers(&mut self) -> BTreeMap<BlockPos, Inventory> {
        std::mem::take(&mut self.containers)
    }
}

/// The players' inventories and what changing one needs.
#[derive(SystemParam)]
pub(crate) struct ItemSystem<'w, 's> {
    pub(super) players: Query<'w, 's, (&'static SessionPlayer, &'static mut Inventory)>,
    pub(super) items: Option<Res<'w, Items>>,
    pub(super) recipes: Option<Res<'w, Recipes>>,
    pub(super) ids: Option<ResMut<'w, ItemIds>>,
    pub(super) limits: Res<'w, InventoryLimits>,
    pub(super) worn: Option<Res<'w, WornItems>>,
    pub(super) holders: Option<Res<'w, Holders>>,
    pub(super) saves: ResMut<'w, ChunkSaves>,
    /// What lies in the world.
    pub(super) ground: Ground<'w>,
    /// The items whose last use is taken.
    broken: Option<ResMut<'w, ItemsBroken>>,
    /// The stacks improved and mended; none where no script runs.
    bettered: Option<ResMut<'w, ItemsBettered>>,
    /// What stacks carry besides their types.
    pub(super) improves: Option<Res<'w, Improves>>,
    pub(super) chances: Local<'s, Chances>,
}

impl ItemSystem<'_, '_> {
    /// Does what `action` asks of the inventory of `player` and of the `container` it has
    /// open, on the `screen` it has open: journaled, then applied, or nothing at all. What it throws flies as `thrown` says, and
    /// stays where it is without it.
    pub(super) fn act(
        &mut self,
        player: Entity,
        action: &SlotAction,
        screen: &OpenScreen,
        container: Option<OpenContainer<'_>>,
        thrown: Option<LyingBody>,
    ) -> Result<Acted, Rejected> {
        if !self.saves.accepts_edits() {
            return Err(Rejected::NotSaving);
        }
        let Ok((session, mut inventory)) = self.players.get_mut(player) else {
            return Err(Rejected::NoInventory);
        };
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Err(Rejected::NoInventory);
        };
        let owner = ItemOwner::Player(session.player);
        let thrown = thrown.filter(|_| matches!(action, SlotAction::Drop { .. }));
        let slots = self.limits.slots;
        let recipes = self.recipes.as_deref().map(|recipes| &recipes.0);
        let drawn = self.chances.next();
        let rules = |ground| Rules {
            items,
            slots,
            groups: &screen.groups,
            shown: &screen.worn,
            worn: self.worn.as_deref().map(|worn| &*worn.0),
            grid: screen.grid.as_ref(),
            recipes,
            catalogue: screen.catalogue,
            drawn,
            owner,
            other: (container.as_ref()).map(|open| open.shown().judged(screen)),
            ground,
        };
        let place = match thrown {
            Some(body) => {
                // Room is made for it, which may take a look at a whole chunk, only when it misses nothing
                // else.
                if let Err(why) = actions::plan(&inventory, &rules(None), action, || None)
                    && why != Rejected::NoRoom
                {
                    return Err(why);
                }
                let chunk = body.cell().chunk();
                let mut floor = self.ground.open();
                let at =
                    (floor.as_mut()).and_then(|floor| floor.slot(chunk, items, &mut self.saves));
                at.map(|at| (chunk, at, body))
            }
            None => None,
        };
        let ground = place.map(|(_, at, _)| at);
        let planned = actions::plan(&inventory, &rules(ground), action, || ids.allocate())?;
        let (ops, acted) = match planned {
            Planned::Select(slot) => return Ok(Acted::Selected(slot)),
            Planned::Ops(ops) => (ops, Acted::Moved),
            Planned::Made(ops, made) => (ops, Acted::Made(made)),
        };
        let mut floor = place.and_then(|place| Some((place, self.ground.open()?)));
        if let Some(open) = &container {
            let most = self.limits.inner_stacks;
            let sides = [(owner, &*inventory), (open.owner, &*open.inventory)];
            if inside::overfills(&ops, sides, most) {
                return Err(Rejected::Invalid);
            }
            if let ItemOwner::Item(_) = open.owner {
                let more = usize::try_from(opened::grows(&ops, open.owner)).unwrap_or(0);
                if more > 0 && inventory.inside_total().saturating_add(more) > most {
                    // Its client is told again what it took out of a slot.
                    return Err(Rejected::Refused);
                }
            }
        }
        if let Some(((chunk, ..), floor)) = floor.as_ref() {
            // What is thrown carries its stacks: a chunk takes what a load of it reads.
            let fits = ops.iter().all(|op| match *op {
                ItemOp::Move { from, to } if matches!(to.owner, ItemOwner::Lying(_)) => {
                    let side = if from.at.owner == owner {
                        Some(&*inventory)
                    } else {
                        container.as_ref().map(|open| &*open.inventory)
                    };
                    (side.and_then(|side| side.get(from.at.slot)))
                        .is_none_or(|held| floor.takes_inside(*chunk, held))
                }
                _ => true,
            });
            if !fits {
                return Err(Rejected::NoRoom);
            }
        }
        let mut sides = Sides {
            own: (owner, &mut inventory),
            other: container.map(|open| (open.owner, open.inventory)),
            ground: (floor.as_mut())
                .map(|((chunk, at, _), floor)| (at.owner, floor.inventory(*chunk))),
        };
        // Which of the first two the operations changed: each has its revision.
        let mut changed = (false, false);
        for op in ops {
            let inside = (op.owners().iter()).any(|owner| matches!(owner, ItemOwner::Item(_)));
            let recorded = if inside {
                self.saves.record_inside(op.clone(), session.player)
            } else {
                self.saves.record_item_op(op.clone())
            };
            // Never refused here: the saves accept edits, and only a reply halts them.
            if !recorded {
                break;
            }
            actions::apply_across(&mut sides, &op);
            for holder in op.owners() {
                changed.0 |= holder == owner || matches!(holder, ItemOwner::Item(_));
                changed.1 |= matches!(holder, ItemOwner::Block(_) | ItemOwner::Item(_));
            }
        }
        if changed.0 {
            sides.own.1.revision = sides.own.1.revision.wrapping_add(1);
        }
        if let Some((owner, theirs)) = sides.other.filter(|_| changed.1) {
            theirs.revision = theirs.revision.wrapping_add(1);
            if let ItemOwner::Item(item) = owner {
                opened::put_back(sides.own.1, item, std::mem::take(&mut theirs.stacks));
            }
        }
        if let Some(((chunk, at, body), mut floor)) = floor {
            let from = (chunk, at.slot);
            let thrown = floor.thrown(from, body, session.player, items, &mut self.saves);
            return Ok(thrown.map_or(acted, Acted::Threw));
        }
        Ok(acted)
    }

    /// What `action` would change in the slots of the `container` `player` has open, if one is, and in what
    /// it wears, make and throw, without doing it: nothing for an action that would do nothing. What is thrown is
    /// said to be whether or not it may lie anywhere.
    pub(super) fn would_move(
        &self,
        player: Entity,
        action: &SlotAction,
        screen: &OpenScreen,
        container: Option<Shown<'_>>,
    ) -> Option<WouldMove> {
        let (session, inventory) = self.players.get(player).ok()?;
        let owner = ItemOwner::Player(session.player);
        let ground = ItemOwner::Lying(ChunkPos::new(0, 0, 0));
        let rules = Rules {
            items: self.items.as_deref()?,
            slots: self.limits.slots,
            groups: &screen.groups,
            shown: &screen.worn,
            worn: self.worn.as_deref().map(|worn| &*worn.0),
            grid: screen.grid.as_ref(),
            recipes: self.recipes.as_deref().map(|recipes| &recipes.0),
            catalogue: screen.catalogue,
            drawn: Drawn::ALL,
            owner,
            other: container.map(|shown| shown.judged(screen)),
            // Anywhere: what is thrown leaves its slot all the same.
            ground: Some(ItemSlot {
                owner: ground,
                slot: 0,
            }),
        };
        // Nothing is made of this plan: any id will do for a part cut off.
        let ids = || ItemId::new(u64::MAX);
        let (ops, times) = match actions::plan(inventory, &rules, action, ids) {
            Ok(Planned::Ops(ops)) => (ops, 0),
            // What a recipe takes laid in the grid makes nothing yet.
            Ok(Planned::Made(ops, made)) => {
                let makes = matches!(action, SlotAction::Craft { .. });
                (ops, if makes { made.times } else { 0 })
            }
            Ok(Planned::Select(_)) | Err(_) => {
                return Some(WouldMove {
                    player: session.player,
                    slots: Vec::new(),
                    worn: Vec::new(),
                    times: 0,
                    thrown: None,
                });
            }
        };
        let mut mine = inventory.clone();
        let mut theirs = container.map(|shown| (shown.owner, shown.inventory.clone()));
        let mut thrown = Inventory::default();
        let mut sides = Sides {
            own: (owner, &mut mine),
            other: theirs.as_mut().map(|(owner, held)| (*owner, held)),
            ground: Some((ground, &mut thrown)),
        };
        for op in &ops {
            actions::apply_across(&mut sides, op);
        }
        let slots = (container.zip(theirs)).map_or_else(Vec::new, |(before, (_, after))| {
            moves::slot_changes(before.inventory, &after, before.slots)
        });
        let worn = (self.worn.as_deref()).map_or_else(Vec::new, |worn| {
            worn_changes((inventory, &mine), (&ops, owner), &worn.0)
        });
        // One stack at most: the slot said to be free above.
        let thrown = thrown.get(0).map(|held| {
            let from = ops.iter().find_map(|op| match op {
                ItemOp::Move { from, to } | ItemOp::Split { from, to, .. }
                    if to.owner == ground =>
                {
                    Some(from.at)
                }
                _ => None,
            });
            let own = from.filter(|from| from.owner == owner);
            let slot = own.map(|from| from.slot);
            (slot, held.name.clone(), held.quantity.get())
        });
        Some(WouldMove {
            player: session.player,
            slots,
            worn,
            times,
            thrown,
        })
    }

    /// A tool of type `kind` broke a block (ADR 0023): what that costs, taken from the stack in
    /// `selected` if it is one with a use left, else from the first that is, what is worn last: its use may have
    /// put it on in the frame of the break. Nothing for a player
    /// without one, as where blocks are free: there the tool is what its client says.
    pub(super) fn wear(&mut self, player: Entity, kind: ItemTypeId, selected: u16) {
        let Some(items) = &self.items else {
            return;
        };
        let Some(kind) = items.get(kind) else {
            return;
        };
        let Some(by) = kind
            .durability
            .as_ref()
            .map(|durability| durability.costs.mine)
        else {
            return;
        };
        let Ok((_, inventory)) = self.players.get(player) else {
            return;
        };
        let serves = |held: &HeldStack| held.name == kind.name && !kind.is_worn_out(held.wear);
        let found = inventory
            .get(selected)
            .filter(|held| serves(held))
            .map(|held| (selected, held.item))
            .or_else(|| {
                let mut stacks = inventory.all();
                stacks.find_map(|(slot, held)| serves(held).then_some((slot, held.item)))
            });
        if let Some((slot, item)) = found {
            self.take_uses(player, (slot, item), by);
        }
    }

    /// Gives back `percent` in a hundred of its uses to what is in `slot` of `player`, once: the same stack,
    /// with all that mods keep on it. Says its type's name and how many uses it has now.
    pub(crate) fn mend_now(
        &mut self,
        player: Entity,
        slot: u16,
        percent: u16,
    ) -> Result<(String, u16), NotMended> {
        if !self.saves.accepts_edits() {
            return Err(NotMended::NotSaving);
        }
        let items = self.items.as_ref().ok_or(NotMended::NeverWears)?;
        let (session, mut inventory) =
            (self.players.get_mut(player)).map_err(|_| NotMended::NoInventory)?;
        let at = ItemSlot {
            owner: ItemOwner::Player(session.player),
            slot,
        };
        let (op, uses, better) = mend_at(&inventory, at, items, |wear, max| {
            mended(wear, max, percent)
        })?;
        if !self.saves.record_item_op(op.clone()) {
            return Err(NotMended::NotSaving);
        }
        if let Some(bettered) = &mut self.bettered {
            bettered.note([better]);
        }
        actions::apply(&mut inventory, &op);
        inventory.revision = inventory.revision.wrapping_add(1);
        let name = (inventory.get(slot)).map_or_else(String::new, |held| held.name.clone());
        Ok((name, uses))
    }

    /// Gives back `uses` uses to what is in `slot` of `player`, with what else `changes` does, all of it or nothing.
    pub(crate) fn mend(
        &self,
        changes: &mut Changes,
        player: Entity,
        slot: u16,
        uses: u32,
    ) -> Result<(), &'static str> {
        let (owner, inventory) = self.copy(changes, player)?;
        let at = ItemSlot {
            owner: ItemOwner::Player(owner),
            slot,
        };
        let items = self.items.as_ref().ok_or("the server has no items")?;
        let (op, better) = mend_by(inventory, at, items, uses)?;
        changes.ops.push(op);
        changes.better(better);
        Ok(())
    }

    /// The same of the stack of a container in `slot`, as [`Self::set_data_in`].
    pub(crate) fn mend_in(
        &self,
        changes: &mut Changes,
        in_: ContainerSlots<'_>,
        slot: u16,
        uses: u32,
    ) -> Result<(), &'static str> {
        let at = container_slot(&in_, slot)?;
        let items = self.items.as_ref().ok_or("the server has no items")?;
        let (op, better) = mend_by(in_.inventory, at, items, uses)?;
        changes.ops.push(op);
        changes.better(better);
        Ok(())
    }

    /// What `held` carries comes to.
    pub(crate) fn betters(&self, held: &HeldStack) -> Betters {
        let known = self.improves.as_ref().zip(self.items.as_ref());
        known.map_or_else(Betters::default, |(improves, items)| {
            improves.of(held, items)
        })
    }

    /// The improvement `name` on what is in `slot` of `player`, at `level` or one more than it has, 0 taking it away: the
    /// level it has then.
    pub(crate) fn improve_now(
        &mut self,
        player: Entity,
        slot: u16,
        asked: (&str, Option<u8>),
    ) -> Result<u8, NotBettered> {
        if !self.saves.accepts_edits() {
            return Err(NotBettered::NotSaving);
        }
        let items = self.items.as_ref().ok_or(NotBettered::Nothing)?;
        let (session, mut inventory) =
            (self.players.get_mut(player)).map_err(|_| NotBettered::NoInventory)?;
        let at = ItemSlot {
            owner: ItemOwner::Player(session.player),
            slot,
        };
        let (op, level, better) =
            betters_at(&inventory, at, items, (asked, self.limits.data_bytes))?;
        if !self.saves.record_item_op(op.clone()) {
            return Err(NotBettered::NotSaving);
        }
        if let Some(bettered) = &mut self.bettered {
            bettered.note([better]);
        }
        actions::apply(&mut inventory, &op);
        inventory.revision = inventory.revision.wrapping_add(1);
        Ok(level)
    }

    /// The same with what else `changes` does, all of it or nothing.
    pub(crate) fn improve(
        &self,
        changes: &mut Changes,
        player: Entity,
        slot: u16,
        asked: (&str, Option<u8>),
    ) -> Result<(), &'static str> {
        let most = self.limits.data_bytes;
        let (owner, inventory) = self.copy(changes, player)?;
        let at = ItemSlot {
            owner: ItemOwner::Player(owner),
            slot,
        };
        let items = self.items.as_ref().ok_or("the server has no items")?;
        let (op, _, better) =
            betters_at(inventory, at, items, (asked, most)).map_err(NotBettered::why)?;
        actions::apply(inventory, &op);
        changes.ops.push(op);
        changes.better(better);
        Ok(())
    }

    /// The same of the stack of a container in `slot`, as [`Self::set_data_in`].
    pub(crate) fn improve_in(
        &self,
        changes: &mut Changes,
        in_: ContainerSlots<'_>,
        slot: u16,
        asked: (&str, Option<u8>),
    ) -> Result<(), &'static str> {
        let at = container_slot(&in_, slot)?;
        let items = self.items.as_ref().ok_or("the server has no items")?;
        let most = self.limits.data_bytes;
        let (op, _, better) =
            betters_at(in_.inventory, at, items, (asked, most)).map_err(NotBettered::why)?;
        actions::apply(in_.inventory, &op);
        changes.ops.push(op);
        changes.better(better);
        Ok(())
    }

    /// `by` uses more of the stack `item` in `slot` of `player`, one item that wears, less what its improvements spare:
    /// the last bring it to its end. Nothing for another stack, one worn out, or none to take. Whether they served.
    pub(crate) fn take_uses(
        &mut self,
        player: Entity,
        (slot, item): (u16, ItemId),
        by: u16,
    ) -> bool {
        let Some(by) = NonZeroU16::new(by).filter(|_| self.saves.accepts_edits()) else {
            return false;
        };
        let Some(items) = &self.items else {
            return false;
        };
        let Ok((session, mut inventory)) = self.players.get_mut(player) else {
            return false;
        };
        let Some(held) = (inventory.get(slot))
            .filter(|held| held.item == item && held.quantity == NonZeroU16::MIN)
        else {
            return false;
        };
        let kind = items.id_of(&held.name);
        let durability = kind
            .and_then(|kind| items.get(kind))
            .and_then(|kind| kind.durability.as_ref());
        let Some((kind, durability)) = kind.zip(durability) else {
            return false;
        };
        let by = match self.improves.as_ref().filter(|_| held.data.is_some()) {
            Some(improves) => {
                let drawn = self.chances.next().under(WHOLE);
                let by = improves.of(held, items).worn_by(by.get(), drawn);
                let Some(by) = NonZeroU16::new(by) else {
                    // It served, and lost nothing: what counted on the loss counts anew.
                    inventory.set_changed();
                    return true;
                };
                by
            }
            None => by,
        };
        let ends = by.get() >= durability.max.saturating_sub(held.wear);
        let from = SavedStack {
            item,
            at: ItemSlot {
                owner: ItemOwner::Player(session.player),
                slot,
            },
            quantity: held.quantity,
        };
        let Some(op) = actions::used(from, (held.wear, durability), by) else {
            return false;
        };
        // One that holds stacks is destroyed by nothing: it stays at its last use, which pays for nothing, and
        // is counted anew.
        if matches!(op, ItemOp::Destroy { .. }) && held.holds_stacks() {
            inventory.set_changed();
            return false;
        }
        let recorded = self.saves.record_item_op(op.clone());
        if recorded {
            actions::apply(&mut inventory, &op);
            inventory.revision = inventory.revision.wrapping_add(1);
            if let Some(broken) = self.broken.as_mut().filter(|_| ends) {
                broken.note(player, kind);
            }
        }
        recorded
    }

    /// One item that places `block` leaves the inventory of `player`, who placed it: from the
    /// stack in `selected` if that one places it, else from the first that does. A stack with
    /// data pays only when `held`, from `selected` alone: its data is on the block.
    pub(super) fn take_placed(
        &mut self,
        blocks: &BlockRegistry,
        player: Entity,
        block: BlockId,
        (selected, held_data): (u16, bool),
    ) {
        if !self.saves.accepts_edits() {
            return;
        }
        let Ok((session, mut inventory)) = self.players.get_mut(player) else {
            return;
        };
        let Some(items) = &self.items else {
            return;
        };
        // A stack with stacks inside is never spent, one with data only as the one in the hand.
        let places = |held: &HeldStack| placed_by(items, blocks, &held.name) == Some(block);
        let asks = |held: &HeldStack| placing(items, &held.name);
        let plain = |held: &HeldStack| held.is_plain() && places(held) && asks(held).is_plain();
        let in_hand = inventory.get(selected);
        let found = if held_data {
            in_hand
                .filter(|held| !held.holds_stacks() && places(held))
                .map(|held| (selected, held))
        } else {
            in_hand
                .filter(|held| plain(held))
                .map(|held| (selected, held))
                .or_else(|| inventory.iter().find(|(_, held)| plain(held)))
        };
        let Some((slot, held)) = found else {
            return;
        };
        let Some(count) = NonZeroU16::new(asks(held).consumes.min(held.quantity.get())) else {
            return;
        };
        let op = ItemOp::Destroy {
            from: SavedStack {
                item: held.item,
                at: ItemSlot {
                    owner: ItemOwner::Player(session.player),
                    slot,
                },
                quantity: held.quantity,
            },
            count,
        };
        if self.saves.record_item_op(op.clone()) {
            actions::apply(&mut inventory, &op);
            inventory.revision = inventory.revision.wrapping_add(1);
        }
    }

    /// Makes what `changes` hold of the players' inventories, and journals every operation in
    /// order; the containers are whoever holds them to write back ([`Changes::take_containers`]).
    /// Nothing is made while the saves refuse.
    pub(crate) fn commit(&mut self, changes: &mut Changes) -> Result<(), &'static str> {
        if !self.saves.accepts_edits() {
            return Err(NOT_SAVING);
        }
        for op in changes.ops.drain(..) {
            // Only halted saves refuse, and only a reply halts them: never part of the way.
            if !self.saves.record_item_op(op) {
                return Err(NOT_SAVING);
            }
        }
        for (player, copy) in std::mem::take(&mut changes.players) {
            // Told apart first: a write would have the player sent its inventory again.
            if let Ok((_, mut inventory)) = self.players.get_mut(player)
                && *inventory != copy
            {
                inventory.take_on(copy);
            }
        }
        if let (Some(items), Some(mut floor)) = (&self.items, self.ground.open()) {
            floor.apply_changes(changes, items, &mut self.saves);
        }
        // Once all of it is made: what is refused betters nothing.
        let bettered = std::mem::take(&mut changes.bettered);
        if let Some(noted) = self.bettered.as_mut().filter(|_| !bettered.is_empty()) {
            noted.note(bettered);
        }
        Ok(())
    }

    /// The stacks improved and mended since the last call.
    pub(crate) fn take_bettered(&mut self) -> Vec<Bettered> {
        (self.bettered.as_mut()).map_or_else(Vec::new, |bettered| bettered.take())
    }

    /// The copy in `changes` of what `player` holds, with who it is.
    pub(super) fn copy<'c>(
        &self,
        changes: &'c mut Changes,
        player: Entity,
    ) -> Result<(PlayerId, &'c mut Inventory), &'static str> {
        let Ok((session, inventory)) = self.players.get(player) else {
            return Err("the player has no inventory");
        };
        let copy = changes
            .players
            .entry(player)
            .or_insert_with(|| inventory.clone());
        Ok((session.player, copy))
    }

    /// The type `kind` as the content has it.
    fn kind(&self, kind: ItemTypeId) -> Result<&ItemType, &'static str> {
        let items = self.items.as_ref().ok_or("the server has no items")?;
        items.get(kind).ok_or("no such item")
    }

    /// What new items carry of the value `value` of the pack `pack`, if a stack may carry it.
    pub(crate) fn carried(
        &self,
        pack: &str,
        value: Option<&[u8]>,
        label: Option<&[u8]>,
    ) -> Result<Option<StackData>, &'static str> {
        StackData::of_new(pack, value, label, self.limits.data_bytes)
    }

    /// The recipe `recipe` made `times` times of what `player` holds, all or nothing: asked by a
    /// mod's script, which is the place it is made at.
    pub(crate) fn craft_for(
        &mut self,
        changes: &mut Changes,
        player: Entity,
        (recipe, times): (&str, u32),
    ) -> Result<(), &'static str> {
        let drawn = self.chances.next();
        let slots = self.limits.slots;
        let (owner, inventory) = self.copy(changes, player)?;
        let (Some(items), Some(recipes), Some(ids)) = (&self.items, &self.recipes, &mut self.ids)
        else {
            return Err("the server has no recipes");
        };
        let (recipe, times) = asked_recipe(&recipes.0, recipe, times)?;
        let anywhere = Anywhere {
            items,
            owner: ItemOwner::Player(owner),
            from: u16::MAX,
            // As a gift: onto its stacks past the limit too, but never in a grid.
            merge_below: FIRST_GRID_SLOT,
            free_below: slots,
            takes: &|_, _| true,
        };
        let (ops, held) = craft(&anywhere, inventory, (recipe, times), drawn, ids)?;
        *inventory = held;
        changes.ops.extend(ops);
        Ok(())
    }

    /// The same of what a container holds: its slots take what they take.
    pub(crate) fn craft_in(
        &mut self,
        changes: &mut Changes,
        in_: ContainerSlots<'_>,
        (recipe, times): (&str, u32),
    ) -> Result<(), &'static str> {
        let drawn = self.chances.next();
        let (Some(items), Some(recipes), Some(ids)) = (&self.items, &self.recipes, &mut self.ids)
        else {
            return Err("the server has no recipes");
        };
        let (recipe, times) = asked_recipe(&recipes.0, recipe, times)?;
        let takes = |slot, name: &str| in_.takes.takes(slot, name, items);
        let anywhere = Anywhere {
            items,
            owner: ItemOwner::Block(in_.cell),
            from: in_.slots,
            merge_below: in_.slots,
            free_below: in_.slots,
            takes: &takes,
        };
        let (ops, held) = craft(&anywhere, in_.inventory, (recipe, times), drawn, ids)?;
        *in_.inventory = held;
        changes.ops.extend(ops);
        Ok(())
    }

    /// Takes `count` items of type `kind` from the player `player`, all of them or none, from the
    /// stacks without data: its most worn first, then from its last slots, which leaves the
    /// hand's to last.
    pub(crate) fn take(
        &self,
        changes: &mut Changes,
        player: Entity,
        kind: ItemTypeId,
        count: u32,
    ) -> Result<(), &'static str> {
        let name = &self.kind(kind)?.name;
        let mut ops = Vec::new();
        let (owner, inventory) = self.copy(changes, player)?;
        let held = (ItemOwner::Player(owner), u16::MAX);
        destroy(&mut ops, inventory, held, name, count)?;
        changes.ops.append(&mut ops);
        Ok(())
    }

    /// Gives `count` new items of type `kind` carrying `data` to the player `player`: into its
    /// stacks of the type with the same data and room first, then into free slots. How many were
    /// given, fewer than `count` once the inventory is full.
    pub(crate) fn give(
        &mut self,
        changes: &mut Changes,
        player: Entity,
        kind: ItemTypeId,
        count: u32,
        data: Option<&StackData>,
    ) -> Result<u32, Refused> {
        if !self.saves.accepts_edits() {
            return Err(Refused::NotSaving);
        }
        let mut ops = Vec::new();
        let (owner, inventory) = (self.copy(changes, player)).map_err(|_| Refused::NoInventory)?;
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Err(Refused::NoInventory);
        };
        let kind = items.get(kind).ok_or(Refused::NoInventory)?;
        let into = Room {
            owner: ItemOwner::Player(owner),
            // Past the inventory's slots too, but never in a grid.
            merge_below: FIRST_GRID_SLOT,
            free_below: self.limits.slots,
            takes: &|_| true,
        };
        let mut ids = || ids.allocate();
        let given = fill(&mut ops, &mut ids, inventory, into, (kind, data), count);
        changes.ops.append(&mut ops);
        given
    }

    /// [`Self::give`] of plain items, made at once: what `/give` does.
    pub(crate) fn give_now(
        &mut self,
        player: Entity,
        kind: ItemTypeId,
        count: u32,
    ) -> Result<u32, Refused> {
        let mut changes = Changes::default();
        let given = self.give(&mut changes, player, kind, count, None)?;
        self.commit(&mut changes).map_err(|_| Refused::NotSaving)?;
        Ok(given)
    }

    /// Takes `count` items from the stack of `player` in `slot`, whatever it carries.
    pub(crate) fn take_slot(
        &self,
        changes: &mut Changes,
        player: Entity,
        slot: u16,
        count: u32,
    ) -> Result<(), &'static str> {
        let (owner, inventory) = self.copy(changes, player)?;
        let at = ItemSlot {
            owner: ItemOwner::Player(owner),
            slot,
        };
        let op = destroy_at(inventory, at, count)?;
        changes.ops.push(op);
        Ok(())
    }

    /// Replaces what `pack` keeps on the stack of `player` in `slot`, `None` taking it away.
    pub(crate) fn set_data(
        &self,
        changes: &mut Changes,
        player: Entity,
        slot: u16,
        (pack, value): (&str, Option<&[u8]>),
    ) -> Result<(), &'static str> {
        let most = self.limits.data_bytes;
        let (owner, inventory) = self.copy(changes, player)?;
        let at = ItemSlot {
            owner: ItemOwner::Player(owner),
            slot,
        };
        let op = write_data(inventory, at, (pack, value), most)?;
        changes.ops.extend(op);
        Ok(())
    }

    /// Puts `count` new items of type `kind` carrying `data` in a container, all of them or none:
    /// into its stacks of the type with the same data and room first, then into free slots. `into`
    /// is the copy `changes` holds of it.
    pub(crate) fn give_into(
        &mut self,
        changes: &mut Changes,
        into: ContainerSlots<'_>,
        kind: ItemTypeId,
        count: u32,
        data: Option<&StackData>,
    ) -> Result<(), &'static str> {
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Err("the server has no items");
        };
        let kind = items.get(kind).ok_or("no such item")?;
        let takes = |slot| into.takes.takes(slot, &kind.name, items);
        let slots = (0..into.slots).filter(|&slot| takes(slot));
        if moves::room_in(into.inventory, slots, &kind.name, data, kind.max_stack) < count {
            return Err("no room for them");
        }
        let room = Room {
            owner: ItemOwner::Block(into.cell),
            merge_below: into.slots,
            free_below: into.slots,
            takes: &takes,
        };
        let mut ops = Vec::new();
        let mut ids = || ids.allocate();
        let given = fill(
            &mut ops,
            &mut ids,
            into.inventory,
            room,
            (kind, data),
            count,
        );
        // Room was counted: only the ids can run out.
        if given != Ok(count) {
            return Err("no id is left for a new stack");
        }
        changes.ops.append(&mut ops);
        Ok(())
    }

    /// Takes `count` items of type `kind` out of a container, all of them or none, as
    /// [`Self::take`].
    pub(crate) fn take_from(
        &self,
        changes: &mut Changes,
        from: ContainerSlots<'_>,
        kind: ItemTypeId,
        count: u32,
    ) -> Result<(), &'static str> {
        let name = &self.kind(kind)?.name;
        let held = (ItemOwner::Block(from.cell), from.slots);
        destroy(&mut changes.ops, from.inventory, held, name, count)
    }

    /// Takes `count` items from the stack of a container in `slot`, as [`Self::take_slot`].
    pub(crate) fn take_slot_from(
        &self,
        changes: &mut Changes,
        from: ContainerSlots<'_>,
        slot: u16,
        count: u32,
    ) -> Result<(), &'static str> {
        let at = container_slot(&from, slot)?;
        let op = destroy_at(from.inventory, at, count)?;
        changes.ops.push(op);
        Ok(())
    }

    /// Replaces what `pack` keeps on the stack of a container in `slot`, as [`Self::set_data`].
    pub(crate) fn set_data_in(
        &self,
        changes: &mut Changes,
        in_: ContainerSlots<'_>,
        slot: u16,
        (pack, value): (&str, Option<&[u8]>),
    ) -> Result<(), &'static str> {
        let at = container_slot(&in_, slot)?;
        let op = write_data(in_.inventory, at, (pack, value), self.limits.data_bytes)?;
        changes.ops.extend(op);
        Ok(())
    }

    /// Moves `count` items of type `kind` from the player `player` into a container, or back with
    /// `withdraw`: all of them or none, each stack moved whole keeping its id, wear and data.
    pub(crate) fn transfer(
        &mut self,
        changes: &mut Changes,
        player: Entity,
        container: ContainerSlots<'_>,
        kind: ItemTypeId,
        count: u32,
        withdraw: bool,
    ) -> Result<(), &'static str> {
        let (owner, inventory) = self.copy(changes, player)?;
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Err("the server has no items");
        };
        let kind = items.get(kind).ok_or("no such item")?;
        let (all, accepted) = (
            |_: u16| true,
            |slot| container.takes.takes(slot, &kind.name, items),
        );
        // A player's stacks past the limit are still its own; new ones stay below it.
        let own = Holder {
            owner: ItemOwner::Player(owner),
            inventory,
            slots: if withdraw {
                self.limits.slots
            } else {
                u16::MAX
            },
            takes: &all,
        };
        let theirs = Holder {
            owner: ItemOwner::Block(container.cell),
            inventory: container.inventory,
            slots: container.slots,
            takes: &accepted,
        };
        let (from, to) = if withdraw {
            (theirs, own)
        } else {
            (own, theirs)
        };
        let ids = || ids.allocate();
        let before = to.inventory.inside_total();
        let (ops, from, to) = moves::plan(from, to, &kind.name, kind.max_stack, count, ids)?;
        let after = to.inside_total();
        if after > before && after > self.limits.inner_stacks {
            return Err("too many stacks inside its stacks");
        }
        let (mine, theirs) = if withdraw { (to, from) } else { (from, to) };
        *inventory = mine;
        *container.inventory = theirs;
        changes.ops.extend(ops);
        Ok(())
    }

    /// Moves `count` items of the stack of `player` in `from` into its stack in `slot`, which
    /// holds stacks.
    pub(crate) fn put_inside(
        &mut self,
        changes: &mut Changes,
        player: Entity,
        (slot, from, count): (u16, u16, u32),
    ) -> Result<(), &'static str> {
        let (slots, most) = (self.limits.slots, self.limits.inner_stacks);
        let (owner, inventory) = self.copy(changes, player)?;
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Err("the server has no items");
        };
        let owner = ItemOwner::Player(owner);
        let of = Of {
            owner,
            slots,
            most,
            takes: &|_, _| true,
            holders: self.holders.as_deref().map(|holders| &*holders.0),
        };
        let ops = inside::put(items, ids, inventory, &of, (slot, from, count))?;
        changes.ops.extend(ops);
        Ok(())
    }

    /// Moves `count` items of the stack in `inner`, inside the stack of `player` in `slot`, out
    /// to its other slots.
    pub(crate) fn take_inside(
        &mut self,
        changes: &mut Changes,
        player: Entity,
        (slot, inner, count): (u16, u16, u32),
    ) -> Result<(), &'static str> {
        let (slots, most) = (self.limits.slots, self.limits.inner_stacks);
        let (owner, inventory) = self.copy(changes, player)?;
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Err("the server has no items");
        };
        let owner = ItemOwner::Player(owner);
        let of = Of {
            owner,
            slots,
            most,
            takes: &|_, _| true,
            holders: None,
        };
        let ops = inside::take_out(items, ids, inventory, &of, (slot, inner, count))?;
        changes.ops.extend(ops);
        Ok(())
    }

    /// [`Self::put_inside`] between two slots of a container.
    pub(crate) fn put_inside_in(
        &mut self,
        changes: &mut Changes,
        in_: ContainerSlots<'_>,
        (slot, from, count): (u16, u16, u32),
    ) -> Result<(), &'static str> {
        container_slot(&in_, slot)?;
        container_slot(&in_, from)?;
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Err("the server has no items");
        };
        let of = Of {
            owner: ItemOwner::Block(in_.cell),
            slots: in_.slots,
            most: self.limits.inner_stacks,
            takes: &|_, _| true,
            holders: self.holders.as_deref().map(|holders| &*holders.0),
        };
        let ops = inside::put(items, ids, in_.inventory, &of, (slot, from, count))?;
        changes.ops.extend(ops);
        Ok(())
    }

    /// [`Self::take_inside`] within a container.
    pub(crate) fn take_inside_in(
        &mut self,
        changes: &mut Changes,
        in_: ContainerSlots<'_>,
        (slot, inner, count): (u16, u16, u32),
    ) -> Result<(), &'static str> {
        container_slot(&in_, slot)?;
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Err("the server has no items");
        };
        let of = Of {
            owner: ItemOwner::Block(in_.cell),
            slots: in_.slots,
            most: self.limits.inner_stacks,
            takes: &|slot, name| in_.takes.takes(slot, name, &items.0),
            holders: None,
        };
        let ops = inside::take_out(items, ids, in_.inventory, &of, (slot, inner, count))?;
        changes.ops.extend(ops);
        Ok(())
    }

    /// The stack of `player` in `slot`.
    pub(crate) fn held(&self, player: Entity, slot: u16) -> Option<&HeldStack> {
        self.inventory_of(player)?.get(slot)
    }

    /// All that `player` holds, to be read.
    pub(crate) fn inventory_of(&self, player: Entity) -> Option<&Inventory> {
        let (_, inventory) = self.players.get(player).ok()?;
        Some(inventory)
    }

    /// The player `player` consumed one of the stack `item` in `slot`: one less of it, or one use more
    /// of an item that wears, destroyed at its last. Once one is gone, the item named `leaves` comes in
    /// the slot it freed, else in a stack of it or a free slot. All of it or nothing; why not, in words.
    pub(crate) fn consume(
        &mut self,
        player: Entity,
        slot: u16,
        item: ItemId,
        leaves: Option<&str>,
    ) -> Result<(), &'static str> {
        self.spend(player, (slot, item), None, leaves)
    }

    /// `count` of the stack `item` in `slot` of `player` go, or one use of it when no count is given, as
    /// [`Self::consume`] says.
    pub(crate) fn spend(
        &mut self,
        player: Entity,
        (slot, item): (u16, ItemId),
        count: Option<NonZeroU16>,
        leaves: Option<&str>,
    ) -> Result<(), &'static str> {
        if !self.saves.accepts_edits() {
            return Err(NOT_SAVING);
        }
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Err("the world has no items");
        };
        let Ok((session, mut inventory)) = self.players.get_mut(player) else {
            return Err("the player has no inventory");
        };
        let owner = ItemOwner::Player(session.player);
        let held = (inventory.get(slot))
            .filter(|held| held.item == item)
            .ok_or("the stack is gone")?;
        if held.holds_stacks() {
            return Err("it holds stacks");
        }
        let named = |name: &str| items.id_of(name).and_then(|kind| items.get(kind));
        let from = SavedStack {
            item,
            at: ItemSlot { owner, slot },
            quantity: held.quantity,
        };
        let durability = named(&held.name).and_then(|kind| kind.durability.as_ref());
        if count.is_some_and(|count| count > held.quantity) {
            return Err("they are too few");
        }
        if count.is_none() && durability.is_some() && held.quantity != NonZeroU16::MIN {
            // Stacked before its type had uses: wear is of one.
            return Err("they are several");
        }
        // One past its last use, its type having had more, goes as at its last.
        let one = durability
            .filter(|_| count.is_none())
            .and_then(|durability| actions::used(from, (held.wear, durability), NonZeroU16::MIN))
            .unwrap_or(ItemOp::Destroy {
                from,
                count: count.unwrap_or(NonZeroU16::MIN),
            });
        let goes = matches!(one, ItemOp::Destroy { .. });
        // The last use of one that wears, not one taken whole.
        let ends = durability
            .filter(|wears| count.is_none() && held.wear.saturating_add(1) >= wears.max)
            .and_then(|_| items.id_of(&held.name));
        // Worked out on a copy: refused, nothing changed.
        let mut next = inventory.clone();
        actions::apply(&mut next, &one);
        let left = match leaves.filter(|_| goes) {
            None => None,
            Some(name) => {
                let kind = named(name).ok_or("no such item is left")?;
                let freed = next.get(slot).is_none().then_some(slot);
                let grown = (next.iter())
                    .find(|(_, held)| {
                        held.takes_new(&kind.name, None) && held.quantity.get() < kind.max_stack
                    })
                    .filter(|_| freed.is_none())
                    .map(|(slot, held)| SavedStack {
                        item: held.item,
                        at: ItemSlot { owner, slot },
                        quantity: held.quantity,
                    });
                Some(match grown {
                    Some(into) => ItemOp::Add {
                        into,
                        count: NonZeroU16::MIN,
                    },
                    None => {
                        let slot =
                            (freed.or_else(|| next.free_slot(self.limits.slots))).ok_or(NO_ROOM)?;
                        let stack = SavedStack {
                            item: ids.allocate().ok_or(NO_ID)?,
                            at: ItemSlot { owner, slot },
                            quantity: NonZeroU16::MIN,
                        };
                        let name = kind.name.clone();
                        ItemOp::Create { stack, name }
                    }
                })
            }
        };
        for op in std::iter::once(one).chain(left) {
            // Never refused here: the saves accept edits, and only a reply halts them.
            if !self.saves.record_item_op(op.clone()) {
                return Err(NOT_SAVING);
            }
            actions::apply(&mut inventory, &op);
        }
        inventory.revision = inventory.revision.wrapping_add(1);
        if let Some((kind, broken)) = ends.zip(self.broken.as_mut()) {
            broken.note(player, kind);
        }
        Ok(())
    }

    /// `count` of the stack go, as [`Self::spend`] says, and one of `leaves` comes in their place: that one, when the
    /// player has no room for it or no id is left for it. It is to lie somewhere then.
    pub(crate) fn exchange(
        &mut self,
        player: Entity,
        stack: (u16, ItemId),
        count: NonZeroU16,
        leaves: Option<ItemTypeId>,
    ) -> Result<Option<ItemTypeId>, &'static str> {
        let name = leaves.and_then(|kind| Some(self.items.as_ref()?.get(kind)?.name.clone()));
        match self.spend(player, stack, Some(count), name.as_deref()) {
            Err(NO_ROOM | NO_ID) if leaves.is_some() => {
                self.spend(player, stack, Some(count), None)?;
                Ok(leaves)
            }
            spent => spent.map(|()| None),
        }
    }

    /// Takes what a block worked costs. What then comes out of the block: its rule's table, and the item its player
    /// is left when it has no room for it, or no id is left for it: that one waits for an id. Nothing for what could
    /// not be paid.
    pub(super) fn pay_work(&mut self, worked: &Worked) -> Vec<Gives> {
        let (player, stack, cost) = (worked.player, worked.stack, worked.cost);
        let table = worked.gives.clone().map(Gives::Table);
        let (count, leaves) = match cost {
            WorkCost::Uses(by) => {
                if by > 0 && !self.take_uses(player, stack, by) {
                    debug!(?player, "what worked a block was not worn");
                    return Vec::new();
                }
                return table.into_iter().collect();
            }
            WorkCost::Taken(count, leaves) => (count, leaves),
        };
        match self.exchange(player, stack, count, leaves) {
            Ok(left) => table.into_iter().chain(left.map(Gives::One)).collect(),
            Err(reason) => {
                // Counted at the end of the last frame: never expected.
                debug!(?player, reason, "what worked a block was not taken");
                Vec::new()
            }
        }
    }

    /// The saves, which this holds: for what is saved with a change of items, in the same batch.
    pub(crate) fn saves(&mut self) -> &mut ChunkSaves {
        &mut self.saves
    }

    /// Stops the saves, which this holds: what is in memory is no longer to be trusted.
    pub(crate) fn halt_saves(&mut self, why: &'static str) {
        self.saves.halt(why);
    }

    /// What mods noted of what they were told, saved with what they were given: one batch.
    pub(crate) fn record_mod_data(&mut self, writes: impl IntoIterator<Item = ModWrite>) {
        self.saves.record_mod_data(writes);
    }

    /// The inventory of `player`, moved out while the scripts read it: nothing else may run
    /// before [`Self::give_back`]. Moved, not copied, and marked as unchanged.
    pub(crate) fn lend(&mut self, player: Entity) -> Option<Inventory> {
        let (_, mut inventory) = self.players.get_mut(player).ok()?;
        Some(std::mem::take(inventory.bypass_change_detection()))
    }

    /// Puts back what [`Self::lend`] moved out.
    pub(crate) fn give_back(&mut self, player: Entity, lent: Inventory) {
        if let Ok((_, mut inventory)) = self.players.get_mut(player) {
            *inventory.bypass_change_detection() = lent;
        }
    }
}

/// The slot `slot` of a container, one its screen counts.
fn container_slot(of: &ContainerSlots<'_>, slot: u16) -> Result<ItemSlot, &'static str> {
    if slot >= of.slots {
        return Err("no such slot");
    }
    Ok(ItemSlot {
        owner: ItemOwner::Block(of.cell),
        slot,
    })
}

/// The most times a script asks a recipe made at once.
const MOST_TIMES: u32 = 1024;

/// The recipe of that name, and how many times, if it may be asked so.
fn asked_recipe<'a>(
    recipes: &'a RecipeTable,
    name: &str,
    times: u32,
) -> Result<(&'a Recipe, u16), &'static str> {
    let recipe = recipes.named(name).ok_or("no such recipe")?;
    let times = (u16::try_from(times).ok())
        .filter(|times| (1..=MOST_TIMES).contains(&u32::from(*times)))
        .ok_or("a recipe is made 1 to 1024 times at once")?;
    Ok((recipe, times))
}

/// What `anywhere` does to `held`: room is asked for all the recipe gives, whatever its chance.
fn craft(
    anywhere: &Anywhere<'_>,
    held: &Inventory,
    made: (&Recipe, u16),
    drawn: Drawn,
    ids: &mut ItemIds,
) -> Result<(Vec<ItemOp>, Inventory), &'static str> {
    let why = |why| match why {
        Rejected::Lacking => "not enough of what it takes",
        Rejected::NoRoom => "no room for what it gives",
        Rejected::NoIds => "no id is left for a new stack",
        Rejected::Invalid => "that recipe cannot be made so",
        _ => "it cannot be made",
    };
    let mut any_id = || ItemId::new(u64::MAX);
    anywhere
        .make(held, made, Drawn::ALL, &mut any_id)
        .map_err(why)?;
    let mut new_id = || ids.allocate();
    anywhere.make(held, made, drawn, &mut new_id).map_err(why)
}

/// The stack of `inventory` in the slot `at`, as an operation names it.
fn stack_at(inventory: &Inventory, at: ItemSlot) -> Result<SavedStack, &'static str> {
    let held = inventory.get(at.slot).ok_or("no stack there")?;
    Ok(SavedStack {
        item: held.item,
        at,
        quantity: held.quantity,
    })
}

/// Takes `count` items from the stack in `at`.
fn destroy_at(inventory: &mut Inventory, at: ItemSlot, count: u32) -> Result<ItemOp, &'static str> {
    let from = stack_at(inventory, at)?;
    if (inventory.get(at.slot)).is_some_and(HeldStack::holds_stacks) {
        return Err("it holds stacks");
    }
    let count = (u16::try_from(count).ok())
        .and_then(NonZeroU16::new)
        .filter(|count| *count <= from.quantity)
        .ok_or("fewer are held")?;
    let op = ItemOp::Destroy { from, count };
    actions::apply(inventory, &op);
    Ok(op)
}

/// Writes what `pack` keeps on the stack in `at`: the operation, `None` when that is what it
/// keeps already. All the compartments of a stack together take `most` bytes; taking one away is
/// never refused for it.
fn write_data(
    inventory: &mut Inventory,
    at: ItemSlot,
    (pack, value): (&str, Option<&[u8]>),
    most: usize,
) -> Result<Option<ItemOp>, &'static str> {
    let from = stack_at(inventory, at)?;
    let held = inventory.get(at.slot).and_then(|held| held.data.as_ref());
    let data = StackData::with(held, pack, value);
    if data.as_ref() == held {
        return Ok(None);
    }
    let length = data.as_ref().map_or(0, |data| data.bytes().len());
    // What is past the limit already may still shrink.
    let before = held.map_or(0, |held| held.bytes().len());
    if value.is_some() && length > most && length > before {
        return Err("more data than a stack carries");
    }
    let op = ItemOp::SetData {
        from,
        data: data.as_ref().map(|data| data.bytes().into()),
    };
    actions::apply(inventory, &op);
    Ok(Some(op))
}

/// What mends the stack at `at`, `to` giving the uses it will have lost of those it has lost and of the most it takes;
/// the uses it has then, and what the scripts hear of it.
fn mend_at(
    inventory: &Inventory,
    at: ItemSlot,
    items: &ItemRegistry,
    to: impl FnOnce(u16, u16) -> u16,
) -> Result<(ItemOp, u16, Bettered), NotMended> {
    let from = stack_at(inventory, at).map_err(|_| NotMended::Nothing)?;
    let held = inventory.get(at.slot).ok_or(NotMended::Nothing)?;
    let max = (items.id_of(&held.name))
        .and_then(|id| items.get(id)?.uses())
        // Stacked before its type had uses: wear is of one.
        .filter(|_| held.quantity == NonZeroU16::MIN)
        .ok_or(NotMended::NeverWears)?;
    if held.wear == 0 {
        return Err(NotMended::Whole);
    }
    let to = to(held.wear, max);
    let wear = held.wear;
    let better = Bettered {
        at,
        item: held.name.clone(),
        // A pack may have lowered the most it takes since.
        how: Better::Mended {
            uses: wear.min(max).saturating_sub(to),
        },
    };
    let op = ItemOp::Mend { from, wear, to };
    Ok((op, max.saturating_sub(to), better))
}

/// Gives back `uses` uses to the stack at `at`: the operation, done on `inventory`, and what the scripts hear of it.
fn mend_by(
    inventory: &mut Inventory,
    at: ItemSlot,
    items: &ItemRegistry,
    uses: u32,
) -> Result<(ItemOp, Bettered), &'static str> {
    let back = u16::try_from(uses).unwrap_or(u16::MAX);
    if back == 0 {
        return Err("no uses to give back");
    }
    // A pack may have lowered the most it takes since: it never has more than that left to give back.
    let to = |wear: u16, max: u16| wear.min(max).saturating_sub(back);
    let (op, _, better) = mend_at(inventory, at, items, to).map_err(NotMended::why)?;
    actions::apply(inventory, &op);
    Ok((op, better))
}

/// What gives the stack at `at` the improvement `name` at a level, one more than it has for none, 0 taking it away, within
/// `most` bytes of data; the level it has then, and what the scripts hear of it.
fn betters_at(
    inventory: &Inventory,
    at: ItemSlot,
    items: &ItemRegistry,
    ((name, level), most): ((&str, Option<u8>), usize),
) -> Result<(ItemOp, u8, Bettered), NotBettered> {
    let from = stack_at(inventory, at).map_err(|_| NotBettered::Nothing)?;
    let held = inventory.get(at.slot).ok_or(NotBettered::Nothing)?;
    let before = held.data.as_ref();
    let no = NotBettered::Not;
    let (data, level) = if level == Some(0) {
        let data = without(before, name).ok_or(NotBettered::HasNot)?;
        (data, 0)
    } else {
        let table = items.improvements();
        let item = (items.id_of(&held.name)).ok_or(no(NotImproved::NotForIt))?;
        let number = table.number(name).ok_or(no(NotImproved::Unknown))?;
        improved(before, (table, item), (number, level)).map_err(no)?
    };
    let bytes = |data: Option<&StackData>| data.map_or(0, |data| data.bytes().len());
    if bytes(data.as_ref()) > most.max(bytes(before)) {
        return Err(NotBettered::TooLarge);
    }
    let data = data.map(|data| data.bytes().into());
    let was = (kept(before).into_iter()).find_map(|(on, level)| (on == name).then_some(level));
    let better = Bettered {
        at,
        item: held.name.clone(),
        how: Better::Improved {
            improvement: name.to_owned(),
            was: was.unwrap_or(0),
            level,
        },
    };
    Ok((ItemOp::SetData { from, data }, level, better))
}

/// Where new items may go.
pub(super) struct Room<'a> {
    pub(super) owner: ItemOwner,
    /// The stacks of these slots are topped up.
    pub(super) merge_below: u16,
    /// New stacks take the free ones of these slots.
    pub(super) free_below: u16,
    /// Of those, the slots that take the items.
    pub(super) takes: &'a dyn Fn(u16) -> bool,
}

/// Into `inventory`, `count` items of `kind` as `room` allows, each operation added to `ops`, `new_id`
/// numbering each stack made: how many went in.
pub(super) fn fill(
    ops: &mut Vec<ItemOp>,
    new_id: &mut dyn FnMut() -> Option<ItemId>,
    inventory: &mut Inventory,
    room: Room<'_>,
    (kind, data): (&ItemType, Option<&StackData>),
    count: u32,
) -> Result<u32, Refused> {
    let owner = room.owner;
    let mut left = count;
    for (&slot, stack) in &mut inventory.stacks {
        if slot >= room.merge_below || !(room.takes)(slot) || !stack.takes_new(&kind.name, data) {
            continue;
        }
        let space = kind.max_stack.saturating_sub(stack.quantity.get());
        let Some(added) = part(space, left) else {
            continue;
        };
        let Some(grown) = stack.quantity.checked_add(added.get()) else {
            continue;
        };
        let into = SavedStack {
            item: stack.item,
            at: ItemSlot { owner, slot },
            quantity: stack.quantity,
        };
        ops.push(ItemOp::Add { into, count: added });
        stack.quantity = grown;
        left -= u32::from(added.get());
    }
    while let Some(quantity) = part(kind.max_stack, left) {
        let mut slots = 0..room.free_below;
        let free = slots.find(|&slot| (room.takes)(slot) && inventory.get(slot).is_none());
        let Some(slot) = free else {
            break;
        };
        let Some(item) = new_id() else {
            if left == count {
                return Err(Refused::NoIds);
            }
            break;
        };
        let stack = SavedStack {
            item,
            at: ItemSlot { owner, slot },
            quantity,
        };
        let create = ItemOp::Create {
            stack,
            name: kind.name.clone(),
        };
        actions::apply(inventory, &create);
        ops.push(create);
        if let Some(data) = data {
            let carry = ItemOp::SetData {
                from: stack,
                data: Some(data.bytes().into()),
            };
            actions::apply(inventory, &carry);
            ops.push(carry);
        }
        left -= u32::from(quantity.get());
    }
    match count - left {
        0 => Err(Refused::Full),
        given => Ok(given),
    }
}

/// Destroys `count` items named `name` among the slots of `held` whose stacks have no data, all of
/// them or none, each operation added to `ops`.
fn destroy(
    ops: &mut Vec<ItemOp>,
    inventory: &mut Inventory,
    (owner, slots): (ItemOwner, u16),
    name: &str,
    count: u32,
) -> Result<(), &'static str> {
    if moves::plain(inventory, slots, name) < count {
        return Err("fewer are held");
    }
    let mut found: Vec<(u16, u16, NonZeroU16, ItemId)> = inventory
        .iter()
        .filter(|(slot, held)| *slot < slots && held.name == name && held.is_plain())
        .map(|(slot, held)| (held.wear, slot, held.quantity, held.item))
        .collect();
    found.sort_unstable_by_key(|&(wear, slot, ..)| std::cmp::Reverse((wear, slot)));
    let mut left = count;
    for (_, slot, quantity, item) in found {
        let Some(taken) = part(quantity.get(), left) else {
            break;
        };
        let op = ItemOp::Destroy {
            from: SavedStack {
                item,
                at: ItemSlot { owner, slot },
                quantity,
            },
            count: taken,
        };
        actions::apply(inventory, &op);
        ops.push(op);
        left -= u32::from(taken.get());
    }
    Ok(())
}

/// Wears the tools the frame's breaks used, in the tick's batch after their blocks.
pub(crate) fn wear_tools(
    mut frame: ResMut<'_, FrameEdits>,
    selected: Query<'_, '_, &SelectedSlot>,
    mut owed: Query<'_, '_, &mut OwedUses>,
    mut items: ItemSystem<'_, '_>,
) {
    let used = frame.take_tools_used();
    for &(player, kind) in &used {
        let wears = (items.items.as_ref()).and_then(|items| items.get(kind)?.durability.as_ref());
        if let Some((wears, mut owed)) = wears.zip(owed.get_mut(player).ok()) {
            owed.settled(kind, wears.costs.mine);
        }
    }
    // A frame that never reached the journal stops the saves: nothing more joins them.
    if frame.is_unjournaled() {
        return;
    }
    for (player, kind) in used {
        let slot = selected.get(player).map_or(0, |selected| selected.0);
        items.wear(player, kind, slot);
    }
}

/// Takes the item of each block the frame placed out of an inventory, and what each block it worked costs, in
/// the tick's batch with the block (INV-24).
pub(crate) fn take_placed(
    mut frame: ResMut<'_, FrameEdits>,
    selected: Query<'_, '_, &SelectedSlot>,
    blocks: Option<Res<'_, Blocks>>,
    mut items: ItemSystem<'_, '_>,
) {
    let placed = frame.take_placed();
    let Some(blocks) = blocks else {
        return;
    };
    // First what one stack alone pays: a placement is paid by any that places its block, and would take that one.
    for worked in frame.take_worked() {
        let (at, block) = worked.block;
        for gives in items.pay_work(&worked) {
            frame.turned(at, block, gives);
        }
    }
    for (player, block, held) in placed {
        let slot = selected.get(player).map_or(0, |selected| selected.0);
        items.take_placed(&blocks, player, block, (slot, held));
    }
}

/// The block the item `name` places.
fn placed_by(items: &Items, blocks: &BlockRegistry, name: &str) -> Option<BlockId> {
    let item = items.get(items.id_of(name)?)?;
    blocks.default_state(blocks.type_of(item.places.as_deref()?)?)
}

/// What an item that says nothing asks to place its block.
static PLAIN: Placing = Placing::PLAIN;

/// What the item `name` asks to place its block.
fn placing<'a>(items: &'a Items, name: &str) -> &'a Placing {
    let item = items.id_of(name).and_then(|item| items.get(item));
    item.map_or(&PLAIN, |item| &item.placing)
}

/// What [`count_stocks`] writes of one player.
type Counted = (
    &'static Inventory,
    &'static SelectedSlot,
    &'static mut BlockStock,
    &'static mut HandStock,
    &'static mut AskingHand,
    &'static mut ToolStock,
    &'static mut UseStock,
    &'static mut RoomStock,
);

/// Counts anew what each player whose inventory or hand changed may place, and the tools it has.
pub(crate) fn count_stocks(
    items: Option<Res<'_, Items>>,
    blocks: Option<Res<'_, Blocks>>,
    keeping: Option<Res<'_, BlocksKeeping>>,
    recipes: Option<Res<'_, Recipes>>,
    limits: Option<Res<'_, InventoryLimits>>,
    mut players: Query<'_, '_, Counted, Or<(Changed<Inventory>, Changed<SelectedSlot>)>>,
) {
    let (Some(items), Some(blocks)) = (items, blocks) else {
        return;
    };
    let pours = recipes.as_deref().map(|recipes| recipes.0.worked().pours());
    let slots = limits.map_or(0, |limits| limits.slots);
    for (inventory, selected, stock, hand, asking, tools, in_use, room) in &mut players {
        let (mut stock, mut hand, mut asking) = (stock, hand, asking);
        let (mut tools, mut in_use, mut room) = (tools, in_use, room);
        in_use.0 = inventory.get(selected.0).and_then(|held| {
            let id = items.id_of(&held.name)?;
            let kind = items.get(id).filter(|kind| !kind.is_worn_out(held.wear))?;
            // Stacked before its type had uses: wear is of one, and several would work for nothing.
            if kind.durability.is_some() && held.quantity != NonZeroU16::MIN {
                return None;
            }
            let uses = (kind.durability.as_ref()).map(|wears| wears.max.saturating_sub(held.wear));
            Some(InUse {
                slot: selected.0,
                item: held.item,
                kind: id,
                left: if held.holds_stacks() {
                    0
                } else {
                    held.quantity.get()
                },
                places: placed_by(&items, &blocks, &held.name),
                uses,
            })
        });
        // Counted only for what becomes another item: nothing else asks.
        let becomes_another = pours.zip(in_use.0).is_some_and(|(pours, held)| {
            pours.takes(held.kind) || pours.poured_by(held.kind).is_some()
        });
        room.set_if_neq(if becomes_another {
            room_in(inventory, &items, slots)
        } else {
            RoomStock::default()
        });
        tools.0 = (inventory.iter())
            .filter_map(|(_, held)| {
                let id = items.id_of(&held.name)?;
                let kind = items.get(id)?;
                let left = (kind.durability.as_ref())
                    .map_or(u32::MAX, |wears| wears.max.saturating_sub(held.wear).into());
                (!kind.tools.is_empty() && left > 0).then_some((id, left))
            })
            .fold(BTreeMap::new(), |mut tools, (id, left)| {
                let all: &mut u32 = tools.entry(id).or_default();
                *all = all.saturating_add(left);
                tools
            });
        stock.0.clear();
        for (_, held) in inventory.iter().filter(|(_, held)| held.is_plain()) {
            if placing(&items, &held.name).is_plain()
                && let Some(block) = placed_by(&items, &blocks, &held.name)
            {
                let left = stock.0.entry(block).or_default();
                *left = left.saturating_add(u32::from(held.quantity.get()));
            }
        }
        let in_hand = (inventory.get(selected.0)).filter(|held| !held.holds_stacks());
        let keeps = |block| {
            let keeping = keeping.as_ref()?;
            keeping.kind_of(&blocks, block).ok()
        };
        // The stack in the hand, when its item asks something to place its block, one that keeps the data there is.
        asking.0 = in_hand.and_then(|held| {
            let kind = items.id_of(&held.name)?;
            let each = Some(placing(&items, &held.name)).filter(|asks| !asks.is_plain())?;
            let block = placed_by(&items, &blocks, &held.name)?;
            let data = held.data.as_ref().map(|data| data.bytes().into());
            if data.is_some() {
                keeps(block)?;
            }
            Some(AskingStack {
                block,
                kind,
                left: held.quantity.get().into(),
                each: each.consumes,
                data,
            })
        });
        // Else, when it has data and places a block that keeps some.
        hand.0 = in_hand.filter(|_| asking.0.is_none()).and_then(|held| {
            let block = placed_by(&items, &blocks, &held.name)?;
            keeps(block)?;
            Some(Carried {
                block,
                left: held.quantity.get().into(),
                data: held.data.as_ref()?.bytes().into(),
            })
        });
    }
}

/// The room `inventory` has for new items, in its first `slots` and in its stacks.
fn room_in(inventory: &Inventory, items: &Items, slots: u16) -> RoomStock {
    let mut room = RoomStock {
        free: u16::try_from(
            (0..slots)
                .filter(|&slot| inventory.get(slot).is_none())
                .count(),
        )
        .unwrap_or(u16::MAX),
        ..RoomStock::default()
    };
    for (_, held) in inventory.iter() {
        let Some(id) = items.id_of(&held.name) else {
            continue;
        };
        let most = items.get(id).map_or(0, |kind| kind.max_stack);
        let more = most.saturating_sub(held.quantity.get());
        if more > 0 && held.takes_new(&held.name, None) {
            let all = room.grows.entry(id).or_default();
            *all = all.saturating_add(more.into());
        }
    }
    room
}

/// As much of `left` as `room` holds, `None` for nothing.
pub(super) fn part(room: u16, left: u32) -> Option<NonZeroU16> {
    NonZeroU16::new(u16::try_from(left).map_or(room, |left| left.min(room)))
}
