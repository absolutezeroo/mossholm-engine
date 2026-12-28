//! An item that becomes another by a fluid taken or poured: what it costs, and the room it needs.

use bevy::ecs::system::RunSystemOnce as _;
use game_content::items::ItemType;

use super::*;

const EMPTY: ItemTypeId = ItemTypeId(0);
const FULL: ItemTypeId = ItemTypeId(1);
const CELL: (BlockPos, BlockId) = (BlockPos::new(1, 2, 3), BlockId(4));

/// Two items: the first in stacks of 16, the second in stacks of `most`.
fn items(most: u16) -> ItemRegistry {
    let item = |name: &str, max_stack| ItemType {
        name: name.to_owned(),
        max_stack,
        durability: None,
        places: None,
        tool: None,
        consumed: None,
        cooldown: None,
        holds: None,
        spares_blocks: false,
        strikes: None,
    };
    let registry = game_content::test_support::shipped_registry();
    ItemRegistry::new(vec![item("a:empty", 16), item("a:full", most)], &registry).unwrap()
}

/// Of `left` in the hand, exchanges as many as it may, five at most, with `room`; how many, and the costs.
fn fill(free: bool, left: u16, room: RoomStock, most: u16) -> (usize, Vec<WorkCost>) {
    let mut app = App::new();
    let stack = InUse {
        slot: 3,
        item: ItemId::new(7).unwrap(),
        kind: EMPTY,
        left,
        places: None,
        uses: None,
    };
    let player = (app.world_mut())
        .spawn((UseStock(Some(stack)), room, SaidHand(Some(EMPTY))))
        .id();
    if free {
        let rules = ModeRules {
            free_items: true,
            ..ModeRules::default()
        };
        crate::test_support::live_by(&mut app, player, rules);
    }
    let items = items(most);
    let run = move |mut purse: Purse<'_, '_>| {
        let (mut made, mut costs) = (0, Vec::new());
        for _ in 0..5 {
            let hand = purse.hand(Some(player), Some(&items), (Tick(1), 0));
            if hand.is_none_or(|hand| hand.count == Some(0)) || !purse.has_room(Some(player), FULL)
            {
                break;
            }
            made += 1;
            let cost = purse.exchange(player, FULL, CELL, &items);
            costs.extend(cost.map(|worked| {
                assert_eq!((worked.stack.0, worked.block), (3, CELL));
                assert_eq!(worked.gives, None);
                worked.cost
            }));
        }
        (made, costs)
    };
    app.world_mut().run_system_once(run).unwrap()
}

fn room(free: u16, more: u32) -> RoomStock {
    RoomStock {
        free,
        grows: BTreeMap::from([(FULL, more)]),
    }
}

/// Each full one needs a slot of its own, but the last of the stack, which leaves it its own.
#[test]
fn as_many_are_filled_as_there_is_room_for() {
    for (left, room, most, expected) in [
        (1, room(0, 0), 1, 1),
        (3, room(0, 0), 1, 0),
        (3, room(1, 0), 1, 1),
        (3, room(2, 0), 1, 3),
        (2, room(1, 0), 1, 2),
        // In stacks: one that is there grows, a new one has room for more.
        (4, room(0, 2), 9, 2),
        (4, room(1, 0), 2, 2),
        (4, room(1, 1), 2, 4),
        (0, room(9, 0), 1, 0),
    ] {
        let case = format!("{left} in hand, {room:?}, stacks of {most}");
        let (made, costs) = fill(false, left, room, most);
        assert_eq!(made, expected, "{case}");
        let one = WorkCost::Taken(NonZeroU16::MIN, Some(FULL));
        assert_eq!(costs, vec![one; expected], "{case}");
    }
}

/// Where items are free, the item stays as it is, with room or not.
#[test]
fn nothing_becomes_another_item_where_items_are_free() {
    assert_eq!(fill(true, 3, room(0, 0), 1), (5, Vec::new()));
}

#[test]
fn nobody_has_room_without_a_count() {
    let mut app = App::new();
    let bare = app.world_mut().spawn_empty().id();
    let run =
        move |purse: Purse<'_, '_>| [None, Some(bare)].map(|player| purse.has_room(player, FULL));
    assert_eq!(app.world_mut().run_system_once(run).unwrap(), [false; 2]);
}
