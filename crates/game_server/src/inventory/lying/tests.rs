//! Throwing and picking up, headless: who gets what, what stays, and that no item appears or goes without its
//! operation.

use std::sync::LazyLock;

use bevy::ecs::system::RunSystemOnce as _;
use game_persistence::{PlayerSession, StoredStack};
use game_protocol::{Container, ItemId, MoveInput, Seen, SlotAction, SlotRef};
use game_sim::Items;
use game_voxel::BlockRegistry;
use proptest::prelude::*;

use super::super::actions::Rejected;
use super::super::{InventoryLimits, ItemIds};
use super::*;

const BLOCK: &str = "mossholm_survival:amethyst_block";
const OTHER: &str = "mossholm_survival:amber_lamp";
const U: i32 = SUB_BLOCK_UNITS;
const SLOTS: u16 = 3;
const HERE: ChunkPos = ChunkPos::new(0, 0, 0);

static ITEMS: LazyLock<ItemRegistry> =
    LazyLock::new(|| game_content::test_support::shipped().items);
static BLOCKS: LazyLock<BlockRegistry> =
    LazyLock::new(game_content::test_support::shipped_registry);

/// Two chunks side by side whose floor is at height 0, held by a client, with nobody in them.
fn game() -> App {
    let stone = BLOCKS.id_of("mossholm_survival:stone").unwrap();
    let mut world = VoxelWorld::default();
    let mut chunks = Vec::new();
    for x in 0..=1 {
        for y in -1..=0 {
            let chunk = ChunkPos::new(x, y, 0);
            world.insert_chunk(chunk, game_voxel::ChunkStorage::default());
            chunks.push(chunk);
        }
    }
    for z in 0..32 {
        for x in 0..64 {
            world.set_block(BlockPos::new(x, -1, z), stone);
        }
    }
    let mut app = App::new();
    app.insert_resource(Items(ITEMS.clone()))
        .insert_resource(Blocks(BLOCKS.clone()))
        .insert_resource(world)
        .insert_resource(ChunkHolders::of(chunks))
        .insert_resource(ItemIds::of(1000..u64::MAX))
        .insert_resource(InventoryLimits {
            slots: SLOTS,
            ..InventoryLimits::default()
        })
        .insert_resource(WorldClock::at(1000))
        .init_resource::<Bodies>()
        .init_resource::<ChunkSaves>()
        .init_resource::<Lying>()
        .init_resource::<LyingLimits>()
        .init_resource::<LyingStacks>()
        .add_systems(Update, lie);
    app
}

/// The player `number`, standing at `x` (in units) in the middle of the chunk, with these stacks: a slot, a
/// type and a count, the ids being made of the player's number and the slot.
fn join(app: &mut App, number: u32, x: i32, stacks: &[(u16, &str, u16)]) -> Entity {
    let session = SessionPlayer {
        player: PlayerId::new(number).unwrap(),
        session: PlayerSession::FIRST,
    };
    let stored = stacks.iter().map(|&(slot, name, count)| StoredStack {
        item: ItemId::new(u64::from(number) * 10 + u64::from(slot)).unwrap(),
        name: name.to_owned(),
        quantity: NonZeroU16::new(count).unwrap(),
        slot,
        wear: 0,
        data: None,
        inside: Vec::new(),
    });
    let inventory = Inventory::from_stored(stored.collect());
    let at = SimPos(SubBlockPos::new(x, 0, 16 * U));
    let player = (session, inventory, at, MoveState::default());
    app.world_mut().spawn(player).id()
}

/// What a client that is up to date asks to throw `count` of its slot `slot`, where `body` is.
fn throw(
    app: &mut App,
    player: Entity,
    (slot, count): (u16, u16),
    body: LyingBody,
) -> Result<(), Rejected> {
    let inventory = app.world().get::<Inventory>(player).unwrap();
    let held = inventory.get(slot).unwrap();
    let action = SlotAction::Drop {
        from: Seen {
            at: SlotRef {
                container: Container::Player,
                slot,
            },
            item: held.item,
            count: held.quantity,
            revision: inventory.revision(),
        },
        count: NonZeroU16::new(count).unwrap(),
    };
    app.world_mut()
        .run_system_once(move |mut system: ItemSystem<'_, '_>| {
            system.act(player, &action, &[], None, Some(body))
        })
        .unwrap()
        .map(|_| ())
}

fn ticks(app: &mut App, count: u64) {
    for _ in 0..count {
        let now = app.world().resource::<WorldClock>().ticks();
        app.insert_resource(WorldClock::at(now + 1));
        app.update();
    }
}

fn still(x: i32) -> LyingBody {
    LyingBody::still(SubBlockPos::new(x, 0, 16 * U))
}

/// `(slot, type, quantity)` in slot order.
fn held(app: &App, player: Entity) -> Vec<(u16, String, u16)> {
    let inventory = app.world().get::<Inventory>(player).unwrap();
    let stacks = inventory.iter();
    stacks
        .map(|(slot, held)| (slot, held.name.clone(), held.quantity.get()))
        .collect()
}

/// `(chunk, type, quantity)` of all that lies somewhere, once the two that hold it agree.
fn lying(app: &App) -> Vec<(ChunkPos, String, u16)> {
    let places = app.world().resource::<Lying>();
    let mut all = Vec::new();
    for (&chunk, here) in &app.world().resource::<LyingStacks>().0 {
        assert_eq!(places.len_in(chunk), here.iter().count());
        for (slot, id) in places.in_chunk(chunk) {
            let (lies, held) = (places.get(id).unwrap(), here.get(slot).unwrap());
            assert_eq!((lies.item, lies.count), (held.item, held.quantity));
            all.push((chunk, held.name.clone(), held.quantity.get()));
        }
    }
    all
}

fn recorded(app: &App) -> Vec<ItemOp> {
    app.world().resource::<ChunkSaves>().pending_item_ops()
}

#[test]
fn what_is_thrown_lies_there_and_comes_back_after_a_while() {
    let mut app = game();
    let player = join(&mut app, 1, 5 * U, &[(0, BLOCK, 10)]);
    throw(&mut app, player, (0, 4), still(5 * U)).unwrap();
    assert_eq!(held(&app, player), [(0, BLOCK.to_owned(), 6)]);
    assert_eq!(lying(&app), [(HERE, BLOCK.to_owned(), 4)]);
    assert!(matches!(recorded(&app)[..], [ItemOp::Split { .. }]));
    ticks(&mut app, TAKEN_BACK_AFTER - 1);
    assert_eq!(lying(&app).len(), 1, "too soon for who threw it");
    ticks(&mut app, 1);
    assert_eq!(held(&app, player), [(0, BLOCK.to_owned(), 10)]);
    assert_eq!(lying(&app), []);
    assert!(matches!(
        recorded(&app)[..],
        [ItemOp::Split { .. }, ItemOp::Merge { .. }]
    ));

    // All of it: the stack itself, with its id.
    throw(&mut app, player, (0, 10), still(5 * U)).unwrap();
    assert_eq!(held(&app, player), []);
    assert!(matches!(
        recorded(&app).last(),
        Some(ItemOp::Move { from, .. }) if from.item.get() == 10
    ));
}

#[test]
fn the_nearest_player_gets_it_and_of_two_the_first() {
    for (places, winner) in [([4 * U, 6 * U - 1], 1), ([4 * U, 6 * U], 0)] {
        let mut app = game();
        let thrower = join(&mut app, 9, 20 * U, &[(0, BLOCK, 5)]);
        let players = [
            join(&mut app, 1, places[0], &[]),
            join(&mut app, 2, places[1], &[]),
        ];
        throw(&mut app, thrower, (0, 5), still(5 * U)).unwrap();
        ticks(&mut app, TAKEN_AFTER - 1);
        assert_eq!(lying(&app).len(), 1, "nobody yet");
        ticks(&mut app, 1);
        assert_eq!(held(&app, players[winner]), [(0, BLOCK.to_owned(), 5)]);
        assert_eq!(held(&app, players[1 - winner]), []);
    }
}

#[test]
fn what_does_not_fit_stays_until_there_is_room() {
    let mut app = game();
    let full = [(0, OTHER, 1), (1, BLOCK, 95), (2, OTHER, 1)];
    let player = join(&mut app, 1, 5 * U, &full);
    let thrower = join(&mut app, 2, 20 * U, &[(0, BLOCK, 9)]);
    throw(&mut app, thrower, (0, 9), still(5 * U)).unwrap();
    ticks(&mut app, 40);
    assert_eq!(held(&app, player)[1], (1, BLOCK.to_owned(), 99));
    assert_eq!(lying(&app), [(HERE, BLOCK.to_owned(), 5)]);
    let before = recorded(&app).len();
    ticks(&mut app, 40);
    assert_eq!(recorded(&app).len(), before);
    // A slot is free now: the rest goes there.
    throw(&mut app, player, (2, 1), still(25 * U)).unwrap();
    ticks(&mut app, 1);
    assert_eq!(held(&app, player)[2], (2, BLOCK.to_owned(), 5));
}

#[test]
fn neither_the_dead_nor_those_who_go_through_blocks_pick_up() {
    let mut app = game();
    let player = join(&mut app, 1, 5 * U, &[]);
    let thrower = join(&mut app, 2, 20 * U, &[(0, BLOCK, 9)]);
    throw(&mut app, thrower, (0, 9), still(5 * U)).unwrap();
    app.world_mut().entity_mut(player).insert(Dead::default());
    ticks(&mut app, 40);
    assert_eq!(lying(&app).len(), 1);
    let through = MoveState {
        prev_modes: MoveInput::NOCLIP,
        ..MoveState::default()
    };
    (app.world_mut().entity_mut(player))
        .remove::<Dead>()
        .insert(through);
    ticks(&mut app, 1);
    assert_eq!(lying(&app).len(), 1);
    (app.world_mut().entity_mut(player)).insert(MoveState::default());
    ticks(&mut app, 1);
    assert_eq!(lying(&app), []);
}

#[test]
fn two_alike_side_by_side_become_one() {
    let mut app = game();
    let stacks = [(0, BLOCK, 9), (1, OTHER, 2)];
    let thrower = join(&mut app, 2, 25 * U, &stacks);
    let falls = |x| LyingBody::still(SubBlockPos::new(x, U, 16 * U));
    throw(&mut app, thrower, (0, 4), falls(5 * U)).unwrap();
    ticks(&mut app, 40);
    throw(&mut app, thrower, (0, 5), falls(5 * U + U / 4)).unwrap();
    throw(&mut app, thrower, (1, 2), falls(5 * U)).unwrap();
    ticks(&mut app, 40);
    let mut all = lying(&app);
    all.sort();
    let mut expected = [(HERE, BLOCK.to_owned(), 9), (HERE, OTHER.to_owned(), 2)];
    expected.sort();
    assert_eq!(all, expected);
}

/// The stack changes hands with its chunk, in one operation, and is where the other chunk says.
#[test]
fn one_that_goes_over_the_edge_is_the_other_chunks() {
    let mut app = game();
    let thrower = join(&mut app, 2, 5 * U, &[(0, BLOCK, 9)]);
    let mut body = still(31 * U + U / 2);
    body.at.y = U;
    body.vel.x = U / 5;
    throw(&mut app, thrower, (0, 9), body).unwrap();
    ticks(&mut app, 60);
    let beside = ChunkPos::new(1, 0, 0);
    assert_eq!(lying(&app), [(beside, BLOCK.to_owned(), 9)]);
    let ops = recorded(&app);
    assert!(
        matches!(
            ops[..],
            [ItemOp::Move { .. }, ItemOp::Move { from, to }]
                if from.at.owner == ItemOwner::Lying(HERE) && to.owner == ItemOwner::Lying(beside)
        ),
        "{ops:?}"
    );
}

#[test]
fn it_goes_once_its_time_is_over() {
    let mut app = game();
    app.insert_resource(LyingLimits {
        lifetime: Some(100),
        ..LyingLimits::default()
    });
    let thrower = join(&mut app, 2, 25 * U, &[(0, BLOCK, 9)]);
    throw(&mut app, thrower, (0, 9), still(5 * U)).unwrap();
    ticks(&mut app, 99);
    assert_eq!(lying(&app).len(), 1);
    ticks(&mut app, 1);
    assert_eq!(lying(&app), []);
    assert!(matches!(
        recorded(&app).last(),
        Some(ItemOp::Destroy { .. })
    ));
}

/// Alike ones make room for each other; when none is left, the stack stays in hand.
#[test]
fn a_full_chunk_takes_no_more() {
    let mut app = game();
    app.insert_resource(LyingLimits {
        per_chunk: 2,
        ..LyingLimits::default()
    });
    let stacks = [(0, BLOCK, 9), (1, OTHER, 2), (2, BLOCK, 95)];
    let thrower = join(&mut app, 2, 25 * U, &stacks);
    throw(&mut app, thrower, (0, 1), still(2 * U)).unwrap();
    throw(&mut app, thrower, (0, 1), still(9 * U)).unwrap();
    throw(&mut app, thrower, (1, 2), still(5 * U)).unwrap();
    assert_eq!(lying(&app).len(), 2);
    let refused = throw(&mut app, thrower, (2, 95), still(5 * U));
    assert_eq!(refused, Err(Rejected::NoRoom));
    assert_eq!(held(&app, thrower)[1], (2, BLOCK.to_owned(), 95));
}

#[test]
fn nothing_is_thrown_nor_picked_up_while_the_world_is_not_saved() {
    let mut app = game();
    let player = join(&mut app, 1, 5 * U, &[(0, BLOCK, 9)]);
    let near = join(&mut app, 2, 5 * U, &[]);
    throw(&mut app, player, (0, 4), still(5 * U)).unwrap();
    app.world_mut().resource_mut::<ChunkSaves>().halt("a test");
    let refused = throw(&mut app, player, (0, 5), still(5 * U));
    assert_eq!(refused, Err(Rejected::NotSaving));
    ticks(&mut app, 100);
    assert_eq!(held(&app, near), []);
    assert_eq!(lying(&app).len(), 1);
}

/// A chunk whose stacks are still in the database takes none, and one that leaves forgets its own.
#[test]
fn a_chunk_that_left_is_read_again_before_anything_lies_there() {
    let mut app = game();
    let thrower = join(&mut app, 2, 25 * U, &[(0, BLOCK, 9)]);
    throw(&mut app, thrower, (0, 4), still(5 * U)).unwrap();
    let left = app.world_mut().resource_mut::<Lying>().unload(HERE);
    assert_eq!(left.len(), 1);
    let refused = throw(&mut app, thrower, (0, 5), still(5 * U));
    assert_eq!(refused, Err(Rejected::NoRoom));
    ticks(&mut app, 1);
    assert!(app.world().resource::<LyingStacks>().0.is_empty());
    // Back, in a server without a database: known to be empty.
    app.world_mut().resource_mut::<Lying>().arrived(HERE);
    ticks(&mut app, 1);
    throw(&mut app, thrower, (0, 5), still(5 * U)).unwrap();
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Whatever is thrown where, by whom, and however long it is left: what everybody and the ground hold adds
    /// up to what there was, and no stack is in two places.
    #[test]
    fn no_item_appears_nor_goes(
        acts in prop::collection::vec(
            (0..2_usize, 0..SLOTS, 1..60_u16, 0..60_i32, 0..40_u64),
            1..24,
        ),
    ) {
        let mut app = game();
        let first = [(0, BLOCK, 70), (1, OTHER, 9), (2, BLOCK, 60)];
        let players = [
            join(&mut app, 1, 5 * U, &first),
            join(&mut app, 2, 33 * U, &[(0, BLOCK, 20)]),
        ];
        for (who, slot, count, x, wait) in acts {
            let player = players[who];
            let there = app.world().get::<Inventory>(player).unwrap().get(slot);
            if let Some(most) = there.map(|held| held.quantity.get()) {
                let mut body = still(x * U + U / 2);
                body.at.y = U;
                body.vel.x = U / 6;
                throw(&mut app, player, (slot, count.min(most)), body).unwrap();
            }
            ticks(&mut app, wait);
            let mut sums: BTreeMap<String, u32> = BTreeMap::new();
            for (_, name, count) in lying(&app) {
                *sums.entry(name).or_default() += u32::from(count);
            }
            for player in players {
                for (_, name, count) in held(&app, player) {
                    *sums.entry(name).or_default() += u32::from(count);
                }
            }
            prop_assert_eq!(sums.get(BLOCK), Some(&150));
            prop_assert_eq!(sums.get(OTHER), Some(&9));
            let mut ids: Vec<ItemId> = (app.world().resource::<LyingStacks>().0.values())
                .chain(players.map(|player| app.world().get::<Inventory>(player).unwrap()))
                .flat_map(|inventory| inventory.iter().map(|(_, held)| held.item))
                .collect();
            let all = ids.len();
            ids.sort();
            ids.dedup();
            prop_assert_eq!(ids.len(), all);
        }
    }
}
