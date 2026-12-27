//! What a placement costs, and the tools a player has (ADR 0024). In a world where blocks are paid for ([`PaidBuilding`]),
//! each player places only what its [`BlockStock`] counts: the item system keeps the count from
//! its inventory, and takes the item for each placement the edits noted
//! ([`FrameEdits::placed_block`](super::FrameEdits::placed_block)). The dependency stays one
//! way: the edits never read an inventory.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_voxel::{BlockId, ItemTypeId};

/// Present in a world that does not allow cheats: a placed block comes out of the player's
/// inventory. Absent, blocks are free.
#[derive(Resource, Default, Debug)]
pub(crate) struct PaidBuilding;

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

/// What pays for one block placed.
#[derive(PartialEq, Eq, Debug)]
pub(crate) enum Spent {
    /// Nothing: blocks are free here.
    Free,
    /// An item without data, from any slot.
    Plain,
    /// The item in the hand, whose data goes to the block.
    Held(Arc<[u8]>),
}

/// On a player: the tools with a use left that its inventory held at the end of the last frame.
#[derive(Component, Default, PartialEq, Eq, Debug)]
pub(crate) struct ToolStock(pub BTreeSet<ItemTypeId>);

/// What the edits of a frame are made with: the blocks placed, the tools at work.
#[derive(SystemParam)]
pub(crate) struct Purse<'w, 's> {
    paid: Option<Res<'w, PaidBuilding>>,
    stocks: Query<'w, 's, &'static mut BlockStock>,
    hands: Query<'w, 's, &'static mut HandStock>,
    tools: Query<'w, 's, &'static ToolStock>,
}

impl Purse<'_, '_> {
    /// Whether `player` may pay for one `block`; always, where blocks are free.
    pub(super) fn holds(&self, player: Option<Entity>, block: BlockId) -> bool {
        self.paid.is_none()
            || self.carried(player, block).is_some()
            || player
                .and_then(|player| self.stocks.get(player).ok())
                .is_some_and(|stock| stock.0.get(&block).is_some_and(|&left| left > 0))
    }

    /// The bytes of data the next `block` that `player` places brings with it, when its hand
    /// holds such a stack.
    pub(super) fn carried_len(&self, player: Option<Entity>, block: BlockId) -> Option<usize> {
        let carried = self.paid.as_ref().and(self.carried(player, block))?;
        Some(carried.data.len())
    }

    fn carried(&self, player: Option<Entity>, block: BlockId) -> Option<&Carried> {
        let hand = self.hands.get(player?).ok()?.0.as_ref()?;
        (hand.block == block && hand.left > 0).then_some(hand)
    }

    /// Whether `player` has the tool `kind` its client says it mines with; whatever it says, where blocks are
    /// free, as they give nothing there.
    pub(super) fn has_tool(&self, player: Option<Entity>, kind: ItemTypeId) -> bool {
        self.paid.is_none()
            || player
                .and_then(|player| self.tools.get(player).ok())
                .is_some_and(|tools| tools.0.contains(&kind))
    }

    /// Takes the one `block` that `player` placed out of its count: what pays for it, the stack
    /// in its hand before any other when that one carries data.
    pub(super) fn spend(&mut self, player: Entity, block: BlockId) -> Spent {
        if self.paid.is_none() {
            return Spent::Free;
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
mod tests {
    use bevy::ecs::system::RunSystemOnce as _;

    use super::*;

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
    fn a_paid_world_counts_each_block_placed() {
        let mut app = App::new();
        app.init_resource::<PaidBuilding>();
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
    fn only_a_tool_that_is_held_works_where_blocks_are_paid_for() {
        const TOOL: ItemTypeId = ItemTypeId(3);
        let mut app = App::new();
        let holds = app.world_mut().spawn(ToolStock([TOOL].into())).id();
        let has_none = app.world_mut().spawn(ToolStock::default()).id();
        let has = |app: &mut App, player| {
            app.world_mut()
                .run_system_once(move |purse: Purse<'_, '_>| purse.has_tool(player, TOOL))
                .unwrap()
        };
        assert!(has(&mut app, Some(has_none)), "blocks are free");
        app.init_resource::<PaidBuilding>();
        assert!(has(&mut app, Some(holds)));
        assert!(!has(&mut app, Some(has_none)));
        assert!(!has(&mut app, None));
    }

    #[test]
    fn the_stack_in_the_hand_pays_first_and_gives_its_data() {
        let mut app = App::new();
        app.init_resource::<PaidBuilding>();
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

    #[test]
    fn a_free_world_owes_nothing() {
        let mut app = App::new();
        let player = app.world_mut().spawn_empty().id();
        assert_eq!(
            holds_then_spends(&mut app, player),
            (true, Spent::Free, true)
        );
    }
}
