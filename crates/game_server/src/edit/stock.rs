//! What a placement costs, what a block worked costs, and the tools a player has (ADR 0024). Each
//! player places only what its [`BlockStock`] counts, and works blocks with what its [`UseStock`]
//! does, whatever its mode: what that takes is the mode's to say (ADR 0099, `free_blocks` and
//! `free_items`). The item system keeps the counts from its inventory, and takes what the edits noted
//! ([`FrameEdits::placed_block`](super::FrameEdits::placed_block),
//! [`FrameEdits::worked_block`](super::FrameEdits::worked_block)). The stack in the hand is in both
//! counts: what one takes of it is taken from the other, or it would pay twice in a frame. The
//! dependency stays one way: the edits never read an inventory.

use std::collections::BTreeMap;
use std::num::NonZeroU16;
use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::items::ItemRegistry;
use game_content::modes::ModeRules;
use game_content::recipes::{InHand, Work};
use game_protocol::ItemId;
use game_sim::{PlayModes, PlayerMode, Tick};
use game_voxel::{BlockId, BlockPos, ItemTypeId};

use crate::gaze::SaidHand;
use crate::session::{Cooldowns, SessionPlayer};
use crate::world::ChunkSaves;

/// Whoever may build places any block, and works blocks with what its client says it holds: no inventory is
/// asked, nor changed. For the tests of what is not the inventory: no binary inserts it, and no setting
/// says it.
#[derive(Resource, Default, Debug)]
pub struct AsksNoInventory;

/// On a player: how many of each block it may still place, as its inventory held them at the end
/// of the last frame, less what it placed since.
#[derive(Component, Default, PartialEq, Eq, Debug)]
pub(crate) struct BlockStock(pub BTreeMap<BlockId, u32>);

/// On a player: the stack in its hand that carries data and places a block that keeps some, as
/// it was at the end of the last frame: what is placed of it takes the data with it.
#[derive(Component, Default, PartialEq, Eq, Debug)]
pub(crate) struct HandStock(pub Option<Carried>);

/// A stack of blocks with data.
#[derive(PartialEq, Eq, Debug)]
pub(crate) struct Carried {
    pub block: BlockId,
    /// How many of them it may still place.
    pub left: u32,
    pub data: Arc<[u8]>,
}

/// On a player: the stack in its hand, when its item asks something to place its block
/// ([`Placing`](game_content::items::Placing)). Such an item places from the hand alone, so [`BlockStock`] leaves it out.
#[derive(Component, Default, PartialEq, Eq, Debug)]
pub(crate) struct AskingHand(pub Option<AskingStack>);

/// See [`AskingHand`].
#[derive(PartialEq, Eq, Debug)]
pub(crate) struct AskingStack {
    pub block: BlockId,
    pub kind: ItemTypeId,
    /// How many of the item are left.
    pub left: u32,
    /// How many of them one block takes.
    pub each: u16,
    /// What is kept on the stack: each block placed takes it.
    pub data: Option<Arc<[u8]>>,
}

/// What pays for one block placed.
#[derive(PartialEq, Eq, Debug)]
pub(crate) enum Spent {
    /// Nothing: its blocks are free.
    Free,
    /// An item without data, from any slot.
    Plain,
    /// The item in the hand, without data, as many as it asks for.
    Hand,
    /// The item in the hand, whose data goes to the block.
    Held(Arc<[u8]>),
}

/// On a player: the tools with a use left that its inventory held at the end of the last frame, less what they
/// worked since: how many uses those of each type have together, `u32::MAX` for one that never wears.
#[derive(Component, Default, PartialEq, Eq, Debug)]
pub(crate) struct ToolStock(pub BTreeMap<ItemTypeId, u32>);

/// On a player: the uses already spent that are taken later in the frame, by type of item: those of the blocks it
/// mined, once they are journaled, and those told to the scripts, once these have run. Nothing else is done with
/// them meanwhile.
#[derive(Component, Default, PartialEq, Eq, Debug)]
pub(crate) struct OwedUses(BTreeMap<ItemTypeId, u32>);

impl OwedUses {
    pub(crate) fn of(&self, kind: ItemTypeId) -> u32 {
        self.0.get(&kind).copied().unwrap_or(0)
    }

    pub(crate) fn add(&mut self, kind: ItemTypeId, uses: u16) {
        if uses > 0 {
            let owed = self.0.entry(kind).or_default();
            *owed = owed.saturating_add(uses.into());
        }
    }

    /// `uses` of them are taken, or never will be.
    pub(crate) fn settled(&mut self, kind: ItemTypeId, uses: u16) {
        let left = self.of(kind).saturating_sub(uses.into());
        if left == 0 {
            self.0.remove(&kind);
        } else {
            self.0.insert(kind, left);
        }
    }
}

/// On a player: the stack in its hand, when it may work blocks, as it was at the end of the last frame, less what
/// that took since.
#[derive(Component, Default, PartialEq, Eq, Debug)]
pub(crate) struct UseStock(pub Option<InUse>);

/// On a player whose hand holds what a fluid makes another item of: what its inventory had room for at the end of
/// the last frame, less what came since.
#[derive(Component, Default, PartialEq, Eq, Debug)]
pub(crate) struct RoomStock {
    /// The slots with nothing in them.
    pub free: u16,
    /// How many more of each type its stacks take.
    pub grows: BTreeMap<ItemTypeId, u32>,
}

/// A stack that is no worn-out item.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct InUse {
    pub slot: u16,
    pub item: ItemId,
    pub kind: ItemTypeId,
    /// How many of it may be taken: none of one that holds stacks, which nothing destroys.
    pub left: u16,
    /// The block it places: each one placed comes out of this stack first.
    pub places: Option<BlockId>,
    /// The uses it has left; `None` for one that never wears.
    pub uses: Option<u16>,
}

/// What a block worked costs its player, and what comes out of it once that is taken.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Worked {
    pub player: Entity,
    /// The stack in its hand, and its slot.
    pub stack: (u16, ItemId),
    pub cost: WorkCost,
    /// The block worked, before.
    pub block: (BlockPos, BlockId),
    /// The table of the packs that comes out of it.
    pub gives: Option<Arc<str>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WorkCost {
    /// So many of its uses: none of one that never wears.
    Uses(u16),
    /// So many of the stack, for one of the item it leaves.
    Taken(NonZeroU16, Option<ItemTypeId>),
}

/// What the edits of a frame are made with: the blocks placed, the tools at work.
#[derive(SystemParam)]
pub(crate) struct Purse<'w, 's> {
    asks_none: Option<Res<'w, AsksNoInventory>>,
    modes: PlayModes<'w>,
    in_mode: Query<'w, 's, &'static PlayerMode>,
    stocks: Query<'w, 's, &'static mut BlockStock>,
    hands: Query<'w, 's, &'static mut HandStock>,
    asking: Query<'w, 's, &'static mut AskingHand>,
    tools: Query<'w, 's, &'static mut ToolStock>,
    owed: Query<'w, 's, &'static mut OwedUses>,
    in_use: Query<'w, 's, &'static mut UseStock>,
    rooms: Query<'w, 's, &'static mut RoomStock>,
    /// What the clients say they hold, which counts only with [`AsksNoInventory`].
    said: Query<'w, 's, &'static SaidHand>,
    cooldowns: Query<'w, 's, (&'static mut Cooldowns, &'static SessionPlayer)>,
}

impl Purse<'_, '_> {
    /// The rules of the mode of `player`.
    pub(super) fn rules(&self, player: Entity) -> &ModeRules {
        self.modes.rules(self.in_mode.get(player).ok())
    }

    /// What `player` has in its hand, when that may work blocks.
    pub(super) fn held(&self, player: Entity) -> Option<ItemTypeId> {
        Some(self.in_use.get(player).ok()?.0?.kind)
    }

    /// Whether `kind`, which its client says it mines with, is in the hand of `player`.
    pub(super) fn in_hand(&self, player: Option<Entity>, kind: ItemTypeId) -> bool {
        self.asks_none.is_some() || player.and_then(|player| self.held(player)) == Some(kind)
    }

    /// Whether `player` holds one `block` to place.
    pub(super) fn holds(&self, player: Option<Entity>, block: BlockId) -> bool {
        if let Some(asks) = self.asking(player, block) {
            let free = player.is_some_and(|player| self.rules(player).free_blocks);
            return asks.left >= if free { 1 } else { asks.each.into() };
        }
        self.asks_none.is_some()
            || self.carried(player, block).is_some()
            || player
                .and_then(|player| self.stocks.get(player).ok())
                .is_some_and(|stock| stock.0.get(&block).is_some_and(|&left| left > 0))
    }

    /// The bytes of data the next `block` that `player` places brings with it, when its hand
    /// holds such a stack.
    pub(super) fn carried_len(&self, player: Option<Entity>, block: BlockId) -> Option<usize> {
        if let Some(asks) = self.asking(player, block) {
            return Some(asks.data.as_ref()?.len());
        }
        Some(self.carried(player, block)?.data.len())
    }

    /// The stack in the hand of `player`, when it places `block` and asks something for that.
    pub(super) fn asking(&self, player: Option<Entity>, block: BlockId) -> Option<&AskingStack> {
        let asks = self.asking.get(player?).ok()?.0.as_ref()?;
        (asks.block == block).then_some(asks)
    }

    fn carried(&self, player: Option<Entity>, block: BlockId) -> Option<&Carried> {
        let hand = self.hands.get(player?).ok()?.0.as_ref()?;
        (hand.block == block && hand.left > 0).then_some(hand)
    }

    /// Whether `player` has the tool `kind` its client says it mines with, a use of it left.
    pub(super) fn has_tool(&self, player: Option<Entity>, kind: ItemTypeId) -> bool {
        self.asks_none.is_some()
            || player
                .and_then(|player| Some((player, self.tools.get(player).ok()?)))
                .and_then(|(player, tools)| Some((player, *tools.0.get(&kind)?)))
                .is_some_and(|(player, left)| left > self.owed(player, kind))
    }

    /// The uses that `player` owes of its items of type `kind`.
    fn owed(&self, player: Entity, kind: ItemTypeId) -> u32 {
        self.owed.get(player).map_or(0, |owed| owed.of(kind))
    }

    /// The tool `kind` of `player` broke a block: the uses that costs are owed until they are taken
    /// ([`FrameEdits::used_tool`](super::FrameEdits::used_tool)).
    pub(super) fn mined(&mut self, player: Entity, kind: ItemTypeId, items: Option<&ItemRegistry>) {
        let wears = items
            .filter(|_| !self.rules(player).free_items)
            .and_then(|items| items.get(kind)?.durability.as_ref());
        if let Some(wears) = wears
            && let Ok(mut owed) = self.owed.get_mut(player)
        {
            owed.add(kind, wears.costs.mine);
        }
    }

    /// What `player` may work a block with at `now`: what the server counts in its hand, as many as it wants
    /// where its items are free. `None` for an item that waits for its cooldown for more than `early` ticks.
    pub(super) fn hand(
        &self,
        player: Option<Entity>,
        items: Option<&ItemRegistry>,
        (now, early): (Tick, u32),
    ) -> Option<InHand> {
        let player = player?;
        let free = self.rules(player).free_items;
        let hand = if self.asks_none.is_none() {
            let held = self.in_use.get(player).ok()?.0?;
            let owed = self.owed(player, held.kind);
            if held.uses.is_some_and(|uses| u32::from(uses) <= owed) {
                return None;
            }
            InHand {
                item: held.kind,
                count: (!free).then_some(held.left),
            }
        } else {
            InHand {
                item: self.said.get(player).ok()?.0?,
                count: None,
            }
        };
        let cooldown = items?.get(hand.item)?.cooldown.as_ref();
        let waits = !free
            && cooldown.is_some_and(|cooldown| {
                let known = self.cooldowns.get(player);
                known.is_ok_and(|(known, _)| known.left(&cooldown.group, now) > early)
            });
        (!waits).then_some(hand)
    }

    /// `player` worked the `block` with `hand`, as `work` says: its cooldown starts, and what that costs is taken
    /// out of the counts and returned for the item system: neither where its items are free.
    pub(super) fn work(
        &mut self,
        (player, hand): (Entity, InHand),
        work: &Work,
        block: (BlockPos, BlockId),
        items: &ItemRegistry,
        (now, saves): (Tick, &mut ChunkSaves),
    ) -> Option<Worked> {
        let kind = items.get(hand.item)?;
        if self.rules(player).free_items {
            return None;
        }
        if let Some(cooldown) = &kind.cooldown
            && let Ok((mut cooldowns, session)) = self.cooldowns.get_mut(player)
        {
            cooldowns.start(hand.item, cooldown, now);
            Cooldowns::save(&mut cooldowns, saves, *session, now);
        }
        if self.asks_none.is_some() {
            return None;
        }
        let mut stock = self.in_use.get_mut(player).ok()?;
        let held = stock.0.as_mut()?;
        let (stack, places) = ((held.slot, held.item), held.places);
        let (cost, gone) = if let Some(takes) = NonZeroU16::new(work.takes) {
            held.left = held.left.saturating_sub(takes.get());
            let uses = held.uses;
            if held.left == 0 {
                stock.0 = None;
                // Its uses go with it: it mines nothing more in this frame.
                if let Ok(mut tools) = self.tools.get_mut(player)
                    && let Some(left) = tools.0.get_mut(&hand.item)
                {
                    *left = left.saturating_sub(uses.unwrap_or(0).into());
                }
            }
            (WorkCost::Taken(takes, work.leaves), takes.get())
        } else {
            let by = (kind.durability.as_ref()).map_or(0, |durability| durability.costs.work);
            held.uses = held.uses.map(|uses| uses.saturating_sub(by));
            if held.uses.is_some()
                && let Ok(mut tools) = self.tools.get_mut(player)
                && let Some(left) = tools.0.get_mut(&hand.item)
            {
                *left = left.saturating_sub(by.into());
            }
            let ends = held.uses == Some(0);
            if ends {
                stock.0 = None;
            }
            (WorkCost::Uses(by), u16::from(ends))
        };
        // What goes of the stack is placed no more.
        if let Some(block) = places.filter(|_| gone > 0) {
            self.count_off(player, block, gone);
        }
        Some(Worked {
            player,
            stack,
            cost,
            block,
            gives: work.gives.as_deref().map(Arc::from),
        })
    }

    /// Whether one of the stack in the hand of `player` may become `kind`: the last leaves it its slot. Always,
    /// where its items are free: it stays as it is.
    pub(super) fn has_room(&self, player: Option<Entity>, kind: ItemTypeId) -> bool {
        if self.asks_none.is_some() {
            return true;
        }
        let Some(player) = player else {
            return false;
        };
        if self.rules(player).free_items {
            return true;
        }
        let held = self.in_use.get(player).ok().and_then(|stock| stock.0);
        held.is_some_and(|held| held.left == 1)
            || self.rooms.get(player).is_ok_and(|room| {
                room.free > 0 || room.grows.get(&kind).is_some_and(|&more| more > 0)
            })
    }

    /// One of the stack in the hand of `player` becomes `becomes`, a fluid having been taken or poured, which
    /// changed `cell`: what that costs, for the item system; nothing where its items are free.
    pub(super) fn exchange(
        &mut self,
        player: Entity,
        becomes: ItemTypeId,
        cell: (BlockPos, BlockId),
        items: &ItemRegistry,
    ) -> Option<Worked> {
        if self.asks_none.is_some() || self.rules(player).free_items {
            return None;
        }
        let mut stock = self.in_use.get_mut(player).ok()?;
        let held = stock.0.as_mut()?;
        let (stack, places) = ((held.slot, held.item), held.places);
        held.left = held.left.saturating_sub(1);
        if held.left == 0 {
            // It comes in the slot this frees, as another stack: the hand has it from the next frame on.
            stock.0 = None;
        } else if let Ok(mut room) = self.rooms.get_mut(player) {
            let most = items.get(becomes).map_or(1, |kind| kind.max_stack);
            let room = &mut *room;
            let more = room.grows.entry(becomes).or_default();
            if *more > 0 {
                *more -= 1;
            } else {
                room.free = room.free.saturating_sub(1);
                *more = u32::from(most.saturating_sub(1));
            }
        }
        if let Some(block) = places {
            self.count_off(player, block, 1);
        }
        Some(Worked {
            player,
            stack,
            cost: WorkCost::Taken(NonZeroU16::MIN, Some(becomes)),
            block: cell,
            gives: None,
        })
    }

    /// `count` items that place `block` are no more in the hand of `player`: no placement counts on them.
    fn count_off(&mut self, player: Entity, block: BlockId, count: u16) {
        if let Ok(mut hand) = self.hands.get_mut(player)
            && let Some(carried) = &mut hand.0
            && carried.block == block
        {
            carried.left = carried.left.saturating_sub(count.into());
        } else if let Ok(mut asking) = self.asking.get_mut(player)
            && let Some(asks) = &mut asking.0
            && asks.block == block
        {
            asks.left = asks.left.saturating_sub(count.into());
        } else if let Ok(mut stock) = self.stocks.get_mut(player)
            && let Some(left) = stock.0.get_mut(&block)
        {
            *left = left.saturating_sub(count.into());
        }
    }

    /// Takes the one `block` that `player` placed out of its count: what pays for it, the stack
    /// in its hand before any other when that one carries data. Where blocks are free, only that one is taken:
    /// its data goes with the block, and is not there twice.
    pub(super) fn spend(&mut self, player: Entity, block: BlockId) -> Spent {
        let free = self.rules(player).free_blocks;
        let asks = self.asking(Some(player), block);
        let data = match asks {
            Some(asks) => asks.data.is_some(),
            None => self.carried(Some(player), block).is_some(),
        };
        if self.asks_none.is_some() || (free && !data) {
            return Spent::Free;
        }
        let each = asks.map_or(1, |asks| asks.each);
        // The stack in the hand pays before any other: it works blocks with one less.
        if let Ok(mut in_use) = self.in_use.get_mut(player)
            && let Some(held) = in_use
                .0
                .filter(|held| held.places == Some(block) && held.left > 0)
        {
            let left = held.left.saturating_sub(each);
            in_use.0 = (left > 0).then_some(InUse { left, ..held });
        }
        if let Ok(mut asking) = self.asking.get_mut(player)
            && let Some(asks) = &mut asking.0
            && asks.block == block
        {
            asks.left = asks.left.saturating_sub(each.into());
            return asks.data.clone().map_or(Spent::Hand, Spent::Held);
        }
        if let Ok(mut hand) = self.hands.get_mut(player)
            && let Some(carried) = &mut hand.0
            && carried.block == block
            && carried.left > 0
        {
            carried.left -= 1;
            return Spent::Held(carried.data.clone());
        }
        if let Ok(mut stock) = self.stocks.get_mut(player)
            && let Some(left) = stock.0.get_mut(&block)
        {
            *left = left.saturating_sub(1);
        }
        Spent::Plain
    }
}

#[cfg(test)]
mod exchange_tests;
#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce as _;

    use super::*;
    use crate::test_support::live_by;

    const BLOCK: BlockId = BlockId(1);

    fn holds_then_spends(app: &mut App, player: Entity) -> (bool, Spent, bool) {
        app.world_mut()
            .run_system_once(move |mut purse: Purse<'_, '_>| {
                let before = purse.holds(Some(player), BLOCK);
                let owed = purse.spend(player, BLOCK);
                (before, owed, purse.holds(Some(player), BLOCK))
            })
            .unwrap()
    }

    #[test]
    fn each_block_placed_is_counted() {
        let mut app = App::new();
        let player = app
            .world_mut()
            .spawn(BlockStock(BTreeMap::from([(BLOCK, 1)])))
            .id();
        assert_eq!(
            holds_then_spends(&mut app, player),
            (true, Spent::Plain, false)
        );
        let empty = app.world_mut().spawn(BlockStock::default()).id();
        assert!(!holds_then_spends(&mut app, empty).0);
        // No count, or no player: nothing to pay with.
        let none = app.world_mut().spawn_empty().id();
        assert!(!holds_then_spends(&mut app, none).0);
        let unknown = app
            .world_mut()
            .run_system_once(|purse: Purse<'_, '_>| purse.holds(None, BLOCK))
            .unwrap();
        assert!(!unknown);
    }

    #[test]
    fn only_a_tool_that_is_held_works() {
        const TOOL: ItemTypeId = ItemTypeId(3);
        let mut app = App::new();
        let holds = app
            .world_mut()
            .spawn(ToolStock(BTreeMap::from([(TOOL, 1)])))
            .id();
        let has_none = app.world_mut().spawn(ToolStock::default()).id();
        let has = |app: &mut App, player| {
            app.world_mut()
                .run_system_once(move |purse: Purse<'_, '_>| purse.has_tool(player, TOOL))
                .unwrap()
        };
        assert!(has(&mut app, Some(holds)));
        assert!(!has(&mut app, Some(has_none)));
        assert!(!has(&mut app, None));
        // As many uses as wanted, of what it holds alone.
        for player in [holds, has_none] {
            live_by(&mut app, player, free_items());
        }
        assert!(has(&mut app, Some(holds)));
        assert!(!has(&mut app, Some(has_none)));
        app.init_resource::<AsksNoInventory>();
        assert!(has(&mut app, Some(has_none)));
    }

    #[test]
    fn the_stack_in_the_hand_pays_first_and_gives_its_data() {
        let mut app = App::new();
        let data: Arc<[u8]> = vec![7].into();
        let player = app
            .world_mut()
            .spawn((
                BlockStock(BTreeMap::from([(BLOCK, 1)])),
                HandStock(Some(Carried {
                    block: BLOCK,
                    left: 1,
                    data: data.clone(),
                })),
            ))
            .id();
        assert_eq!(
            holds_then_spends(&mut app, player),
            (true, Spent::Held(data), true)
        );
        assert_eq!(
            holds_then_spends(&mut app, player),
            (true, Spent::Plain, false)
        );
    }

    fn free_blocks() -> ModeRules {
        ModeRules {
            free_blocks: true,
            ..ModeRules::default()
        }
    }

    fn free_items() -> ModeRules {
        ModeRules {
            free_items: true,
            ..ModeRules::default()
        }
    }

    /// Where blocks are free, a block must be held and stays; but one with data goes, or it would be there twice.
    #[test]
    fn a_free_block_must_be_held_and_costs_nothing_without_data() {
        let mut app = App::new();
        let holds = (app.world_mut())
            .spawn(BlockStock(BTreeMap::from([(BLOCK, 1)])))
            .id();
        let has_none = app.world_mut().spawn(BlockStock::default()).id();
        for player in [holds, has_none] {
            live_by(&mut app, player, free_blocks());
        }
        for _ in 0..3 {
            let done = holds_then_spends(&mut app, holds);
            assert_eq!(done, (true, Spent::Free, true));
        }
        assert!(!holds_then_spends(&mut app, has_none).0);
        let data: Arc<[u8]> = vec![7].into();
        let carried = Carried {
            block: BLOCK,
            left: 1,
            data: data.clone(),
        };
        (app.world_mut().entity_mut(has_none)).insert(HandStock(Some(carried)));
        let done = holds_then_spends(&mut app, has_none);
        assert_eq!(done, (true, Spent::Held(data), false));
        // Free items say nothing of blocks.
        live_by(&mut app, holds, free_items());
        let done = holds_then_spends(&mut app, holds);
        assert_eq!(done, (true, Spent::Plain, false));
    }

    /// An item that asks for three of it pays from the hand alone, whatever else places the same block.
    #[test]
    fn an_item_that_asks_for_several_pays_them_from_the_hand() {
        let mut app = App::new();
        let hand = |left| {
            AskingHand(Some(AskingStack {
                block: BLOCK,
                kind: TOOL,
                left,
                each: 3,
                data: None,
            }))
        };
        let player = (app.world_mut())
            .spawn((BlockStock(BTreeMap::from([(BLOCK, 9)])), hand(5)))
            .id();
        let done = holds_then_spends(&mut app, player);
        assert_eq!(done, (true, Spent::Hand, false));
        assert_eq!(app.world().get::<AskingHand>(player), Some(&hand(2)));
        // Where blocks are free, one held is enough, and it stays.
        live_by(&mut app, player, free_blocks());
        let done = holds_then_spends(&mut app, player);
        assert_eq!(done, (true, Spent::Free, true));
    }

    #[test]
    fn nothing_is_asked_of_who_has_no_inventory_to_ask() {
        let mut app = App::new();
        app.init_resource::<AsksNoInventory>();
        let player = app.world_mut().spawn_empty().id();
        assert_eq!(
            holds_then_spends(&mut app, player),
            (true, Spent::Free, true)
        );
    }

    /// What works blocks: `cooldown` in its file, wears, `takes` of it gone at each.
    fn works(takes: u16) -> (ItemRegistry, Work) {
        use game_content::items::{Cooldown, Durability, ItemType};
        use game_content::recipes::Makes;
        let item = ItemType {
            max_stack: 1,
            durability: Some(Durability::of(9)),
            cooldown: Some(Cooldown {
                lasts_ms: 1000,
                group: "a:tools".to_owned(),
            }),
            ..ItemType::plain("a:tool")
        };
        let registry = game_content::test_support::shipped_registry();
        let work = Work {
            by: vec![TOOL],
            takes,
            faces: vec![0x3f],
            clear: false,
            makes: Makes::Block("a:other".to_owned()),
            leaves: None,
            gives: Some("a:chips".to_owned()),
        };
        (ItemRegistry::new(vec![item], &registry).unwrap(), work)
    }

    const TOOL: ItemTypeId = ItemTypeId(0);
    fn stack() -> InUse {
        InUse {
            slot: 3,
            item: ItemId::new(7).unwrap(),
            kind: TOOL,
            left: 1,
            places: None,
            uses: Some(2),
        }
    }

    /// Works a block at tick 10, then asks what is in the hand at once and once the wait is over.
    fn work_once(free: bool, takes: u16, stack: InUse) -> (Option<Worked>, [Option<InHand>; 3]) {
        let mut app = App::new();
        app.init_resource::<ChunkSaves>();
        let session = SessionPlayer {
            player: game_protocol::PlayerId::new(1).unwrap(),
            session: game_persistence::PlayerSession::FIRST,
        };
        let player = (app.world_mut())
            .spawn((
                session,
                Cooldowns::default(),
                UseStock(Some(stack)),
                SaidHand(Some(TOOL)),
            ))
            .id();
        if free {
            live_by(&mut app, player, free_items());
        }
        let (items, work) = works(takes);
        let run = move |mut purse: Purse<'_, '_>, mut saves: ResMut<'_, ChunkSaves>| {
            let hand =
                |purse: &Purse<'_, '_>, now| purse.hand(Some(player), Some(&items), (Tick(now), 0));
            let before = hand(&purse, 10);
            let block = (BlockPos::new(1, 2, 3), BLOCK);
            let cost = before.and_then(|held| {
                purse.work((player, held), &work, block, &items, (Tick(10), &mut saves))
            });
            (cost, [before, hand(&purse, 11), hand(&purse, 40)])
        };
        app.world_mut().run_system_once(run).unwrap()
    }

    #[test]
    fn what_works_a_block_is_counted_down_and_waits() {
        let hand = |count| Some(InHand { item: TOOL, count });
        let cost = |cost| {
            Some(Worked {
                player: Entity::PLACEHOLDER,
                stack: (3, ItemId::new(7).unwrap()),
                cost,
                block: (BlockPos::new(1, 2, 3), BLOCK),
                gives: Some("a:chips".into()),
            })
        };
        let of = |(worked, hands): (Option<Worked>, [Option<InHand>; 3])| {
            let worked = worked.map(|worked| Worked {
                player: Entity::PLACEHOLDER,
                ..worked
            });
            (worked, hands)
        };
        // One use of two: it is there again once its cooldown is over.
        assert_eq!(
            of(work_once(false, 0, stack())),
            (
                cost(WorkCost::Uses(1)),
                [hand(Some(1)), None, hand(Some(1))]
            )
        );
        // The last use, and the last of the stack.
        let last = InUse {
            uses: Some(1),
            ..stack()
        };
        assert_eq!(
            of(work_once(false, 0, last)),
            (cost(WorkCost::Uses(1)), [hand(Some(1)), None, None])
        );
        assert_eq!(
            of(work_once(false, 1, stack())),
            (
                cost(WorkCost::Taken(NonZeroU16::MIN, None)),
                [hand(Some(1)), None, None]
            )
        );
        // Where items are free it waits for nothing, and costs nothing.
        assert_eq!(
            of(work_once(true, 1, stack())),
            (None, [hand(None), hand(None), hand(None)])
        );
    }

    /// One item that places a block and is taken by a rule, or ends by it: in one frame it pays for one of the
    /// two, whichever comes first, with data on it or not.
    #[test]
    fn a_stack_pays_once_for_a_placement_and_a_block_worked() {
        let last = |left| InUse {
            left,
            places: Some(BLOCK),
            uses: Some(1),
            ..stack()
        };
        for (takes, carries, places_first) in [
            (1, false, true),
            (1, false, false),
            (1, true, true),
            (1, true, false),
            (0, false, true),
            (0, false, false),
        ] {
            let mut app = App::new();
            app.init_resource::<ChunkSaves>();
            let carried = carries.then(|| Carried {
                block: BLOCK,
                left: 1,
                data: [7].into(),
            });
            let plain = BTreeMap::from([(BLOCK, u32::from(!carries))]);
            let player = (app.world_mut())
                .spawn((
                    UseStock(Some(last(1))),
                    BlockStock(plain),
                    HandStock(carried),
                ))
                .id();
            let (items, work) = works(takes);
            let run = move |mut purse: Purse<'_, '_>, mut saves: ResMut<'_, ChunkSaves>| {
                let mut paid = 0;
                for places in [places_first, !places_first] {
                    if places {
                        if purse.holds(Some(player), BLOCK) {
                            purse.spend(player, BLOCK);
                            paid += 1;
                        }
                    } else if let Some(hand) = purse.hand(Some(player), Some(&items), (Tick(1), 0))
                    {
                        let block = (BlockPos::new(1, 2, 3), BlockId(2));
                        let by = (player, hand);
                        paid += usize::from(
                            (purse.work(by, &work, block, &items, (Tick(1), &mut saves))).is_some(),
                        );
                    }
                }
                paid
            };
            let paid = app.world_mut().run_system_once(run).unwrap();
            assert_eq!(
                paid, 1,
                "takes {takes}, data {carries}, places first {places_first}"
            );
        }
    }

    /// A tool taken whole by a rule mines nothing more in the frame, but another of its type does.
    #[test]
    fn a_tool_that_is_taken_mines_no_more() {
        for (uses_in_all, still) in [(2, false), (5, true)] {
            let mut app = App::new();
            app.init_resource::<ChunkSaves>();
            let player = (app.world_mut())
                .spawn((
                    UseStock(Some(stack())),
                    ToolStock(BTreeMap::from([(TOOL, uses_in_all)])),
                ))
                .id();
            let (items, work) = works(1);
            let run = move |mut purse: Purse<'_, '_>, mut saves: ResMut<'_, ChunkSaves>| {
                let hand = purse.hand(Some(player), Some(&items), (Tick(1), 0));
                let block = (BlockPos::new(1, 2, 3), BLOCK);
                let by = (player, hand.unwrap());
                let taken = purse.work(by, &work, block, &items, (Tick(1), &mut saves));
                (taken.is_some(), purse.has_tool(Some(player), TOOL))
            };
            let after = app.world_mut().run_system_once(run).unwrap();
            assert_eq!(after, (true, still), "{uses_in_all} uses");
        }
    }

    /// A tool at its last use serves once in a frame, to break a block or to work one, whichever comes first.
    #[test]
    fn a_last_use_is_spent_once_mining_or_working() {
        for (uses, mines_first, expected) in
            [(1, true, 1), (1, false, 1), (2, true, 2), (2, false, 2)]
        {
            let mut app = App::new();
            app.init_resource::<ChunkSaves>();
            let held = InUse {
                uses: Some(uses),
                ..stack()
            };
            let player = (app.world_mut())
                .spawn((
                    UseStock(Some(held)),
                    ToolStock(BTreeMap::from([(TOOL, u32::from(uses))])),
                    OwedUses::default(),
                ))
                .id();
            let (items, work) = works(0);
            let run = move |mut purse: Purse<'_, '_>, mut saves: ResMut<'_, ChunkSaves>| {
                let mut served = 0;
                for mines in [mines_first, !mines_first] {
                    if mines {
                        if purse.has_tool(Some(player), TOOL) {
                            purse.mined(player, TOOL, Some(&items));
                            served += 1;
                        }
                    } else if let Some(hand) = purse.hand(Some(player), Some(&items), (Tick(1), 0))
                    {
                        let block = (BlockPos::new(1, 2, 3), BLOCK);
                        let by = (player, hand);
                        purse.work(by, &work, block, &items, (Tick(1), &mut saves));
                        served += 1;
                    }
                }
                served
            };
            let served = app.world_mut().run_system_once(run).unwrap();
            assert_eq!(served, expected, "{uses} left, mines first {mines_first}");
        }
    }

    #[test]
    fn what_is_owed_is_forgotten_once_taken() {
        let mut owed = OwedUses::default();
        owed.add(TOOL, 2);
        owed.add(TOOL, 1);
        owed.settled(TOOL, 2);
        assert_eq!(owed.of(TOOL), 1);
        owed.settled(TOOL, 9);
        assert_eq!(owed, OwedUses::default());
    }
}
