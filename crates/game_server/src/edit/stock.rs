//! What a placement costs, what a block worked costs, and the tools a player has (ADR 0024). In a world where blocks are paid for ([`PaidBuilding`]),
//! each player places only what its [`BlockStock`] counts: the item system keeps the count from
//! its inventory, and takes the item for each placement the edits noted
//! ([`FrameEdits::placed_block`](super::FrameEdits::placed_block)). The dependency stays one
//! way: the edits never read an inventory.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU16;
use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::items::ItemRegistry;
use game_content::recipes::{InHand, Work};
use game_protocol::ItemId;
use game_sim::Tick;
use game_voxel::{BlockId, BlockPos, ItemTypeId};

use crate::gaze::SaidHand;
use crate::session::{Cooldowns, SessionPlayer};
use crate::world::ChunkSaves;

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

/// On a player: the stack in its hand, when it may work blocks, as it was at the end of the last frame, less what
/// that took since.
#[derive(Component, Default, PartialEq, Eq, Debug)]
pub(crate) struct UseStock(pub Option<InUse>);

/// A stack that is no worn-out item.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct InUse {
    pub slot: u16,
    pub item: ItemId,
    pub kind: ItemTypeId,
    /// How many of it may be taken: none of one that holds stacks, which nothing destroys.
    pub left: u16,
    /// The uses it has left; `None` for one that never wears.
    pub uses: Option<u16>,
}

/// What a block worked costs its player.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Worked {
    pub player: Entity,
    /// The stack in its hand, and its slot.
    pub stack: (u16, ItemId),
    pub cost: WorkCost,
    /// The block worked, before.
    pub block: (BlockPos, BlockId),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WorkCost {
    /// So many of its uses.
    Uses(u16),
    /// So many of the stack, for one of the item it leaves.
    Taken(NonZeroU16, Option<ItemTypeId>),
}

/// What the edits of a frame are made with: the blocks placed, the tools at work.
#[derive(SystemParam)]
pub(crate) struct Purse<'w, 's> {
    paid: Option<Res<'w, PaidBuilding>>,
    stocks: Query<'w, 's, &'static mut BlockStock>,
    hands: Query<'w, 's, &'static mut HandStock>,
    tools: Query<'w, 's, &'static ToolStock>,
    in_use: Query<'w, 's, &'static mut UseStock>,
    /// What the clients say they hold, which counts only where nothing is paid for.
    said: Query<'w, 's, &'static SaidHand>,
    cooldowns: Query<'w, 's, (&'static mut Cooldowns, &'static SessionPlayer)>,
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

    /// What `player` may work a block with at `now`: what the server counts in its hand, or what its client says it
    /// holds where blocks are free. `None` for an item that waits for its cooldown for more than `early` ticks.
    pub(super) fn hand(
        &self,
        player: Option<Entity>,
        items: Option<&ItemRegistry>,
        (now, early): (Tick, u32),
    ) -> Option<InHand> {
        let player = player?;
        let hand = if self.paid.is_some() {
            let held = self.in_use.get(player).ok()?.0?;
            InHand {
                item: held.kind,
                count: Some(held.left),
            }
        } else {
            InHand {
                item: self.said.get(player).ok()?.0?,
                count: None,
            }
        };
        let cooldown = items?.get(hand.item)?.cooldown.as_ref();
        let waits = cooldown.is_some_and(|cooldown| {
            let known = self.cooldowns.get(player);
            known.is_ok_and(|(known, _)| known.left(&cooldown.group, now) > early)
        });
        (!waits).then_some(hand)
    }

    /// `player` worked the `block` with `hand`, as `work` says: its cooldown starts, whoever pays or not, and what
    /// that costs is taken out of the count and returned for the item system, if anything.
    pub(super) fn work(
        &mut self,
        (player, hand): (Entity, InHand),
        work: &Work,
        block: (BlockPos, BlockId),
        items: &ItemRegistry,
        (now, saves): (Tick, &mut ChunkSaves),
    ) -> Option<Worked> {
        let kind = items.get(hand.item)?;
        if let Some(cooldown) = &kind.cooldown
            && let Ok((mut cooldowns, session)) = self.cooldowns.get_mut(player)
        {
            cooldowns.start(hand.item, cooldown, now);
            Cooldowns::save(&mut cooldowns, saves, *session, now);
        }
        self.paid.as_ref()?;
        let mut stock = self.in_use.get_mut(player).ok()?;
        let held = stock.0.as_mut()?;
        let (stack, cost) = if let Some(takes) = NonZeroU16::new(work.takes) {
            held.left = held.left.saturating_sub(takes.get());
            let gone = held.left == 0;
            let stack = (held.slot, held.item);
            if gone {
                stock.0 = None;
            }
            (stack, WorkCost::Taken(takes, work.leaves))
        } else {
            let by = kind.durability.as_ref()?.costs.work;
            let left = held.uses?.saturating_sub(by);
            held.uses = Some(left);
            let stack = (held.slot, held.item);
            if left == 0 {
                stock.0 = None;
            }
            (stack, WorkCost::Uses(by))
        };
        Some(Worked {
            player,
            stack,
            cost,
            block,
        })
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

    /// What works blocks: `cooldown` in its file, wears, `takes` of it gone at each.
    fn works(takes: u16) -> (ItemRegistry, Work) {
        use game_content::items::{Cooldown, Durability, ItemType};
        use game_content::recipes::Makes;
        let item = ItemType {
            name: "a:tool".to_owned(),
            max_stack: 1,
            durability: Some(Durability::of(9)),
            places: None,
            tool: None,
            consumed: None,
            cooldown: Some(Cooldown {
                lasts_ms: 1000,
                group: "a:tools".to_owned(),
            }),
            holds: None,
        };
        let registry = game_content::test_support::shipped_registry();
        let work = Work {
            by: vec![TOOL],
            takes,
            faces: vec![0x3f],
            clear: false,
            makes: Makes::Block("a:other".to_owned()),
            leaves: None,
            gives: None,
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
            uses: Some(2),
        }
    }

    /// Works a block at tick 10, then asks what is in the hand at once and once the wait is over.
    fn work_once(paid: bool, takes: u16, stack: InUse) -> (Option<Worked>, [Option<InHand>; 3]) {
        let mut app = App::new();
        if paid {
            app.init_resource::<PaidBuilding>();
        }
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
            of(work_once(true, 0, stack())),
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
            of(work_once(true, 0, last)),
            (cost(WorkCost::Uses(1)), [hand(Some(1)), None, None])
        );
        assert_eq!(
            of(work_once(true, 1, stack())),
            (
                cost(WorkCost::Taken(NonZeroU16::MIN, None)),
                [hand(Some(1)), None, None]
            )
        );
        // Where blocks are free it waits all the same, and costs nothing.
        assert_eq!(
            of(work_once(false, 1, stack())),
            (None, [hand(None), None, hand(None)])
        );
    }
}
