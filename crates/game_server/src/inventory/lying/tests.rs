//! Throwing and picking up, headless: who gets what, what stays, and that no item appears or goes without its
//! operation.

use crate::realm::{InRealm, MainState as _, RealmBlocks, entity_of, open_realm};
use std::sync::{Arc, LazyLock};

use bevy::ecs::system::RunSystemOnce as _;
use game_content::blocks::{PackSource, load_packs};
use game_content::pack::parse_manifest;
use game_content::pack_rules::{HarmSource, load_harms};
use game_content::test_support::{
    ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST, GAME_DIR, GAME_HARM_FILES, GAME_MANIFEST,
};
use game_content::{items::ItemTags, pack_rules::load_holders};
use game_persistence::{LyingPlace, PlayerSession, RealmId, StoredStack};
use game_protocol::{Container, ItemId, MoveInput, Seen, SlotAction, SlotRef};
use game_sim::Items;
use game_voxel::BlockRegistry;
use proptest::prelude::*;

use super::super::actions::{OpenScreen, Rejected};
use super::super::system::{Acted, Changes};
use super::super::{Holders, InventoryLimits, ItemIds};
use super::*;
use crate::mechanisms::TouchRules;

pub(super) const BLOCK: &str = "mossholm_survival:amethyst_block";
pub(super) const OTHER: &str = "mossholm_survival:amber_lamp";
pub(super) const U: i32 = SUB_BLOCK_UNITS;
const SLOTS: u16 = 3;
/// The ticks before anybody picks up a stack of an item that says nothing, and before who threw it does.
pub(super) const TAKEN_AFTER: u64 = 15;
pub(super) const TAKEN_BACK_AFTER: u64 = 60;
pub(super) const HERE: ChunkPos = ChunkPos::new(0, 0, 0);

pub(super) static ITEMS: LazyLock<ItemRegistry> =
    LazyLock::new(|| game_content::test_support::shipped().items);
pub(super) static BLOCKS: LazyLock<BlockRegistry> =
    LazyLock::new(game_content::test_support::shipped_registry);

/// Two chunks side by side whose floor is at height 0, held by a client, with nobody in them.
pub(super) fn game() -> App {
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
        .insert_main(RealmBlocks(world))
        .insert_main(ChunkHolders::of(chunks))
        .insert_resource(ItemIds::of(1000..u64::MAX))
        .insert_resource(InventoryLimits {
            slots: SLOTS,
            ..InventoryLimits::default()
        })
        .insert_resource(WorldClock::at(1000))
        .init_resource::<Bodies>()
        .init_resource::<ChunkSaves>()
        .init_main::<Lying>()
        .init_resource::<LyingLimits>()
        .init_main::<LyingStacks>()
        .add_systems(Update, lie);
    app
}

/// The player `number`, standing at `x` (in units) in the middle of the chunk, with these stacks: a slot, a
/// type and a count, the ids being made of the player's number and the slot.
pub(super) fn join(app: &mut App, number: u32, x: i32, stacks: &[(u16, &str, u16)]) -> Entity {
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
pub(super) fn throw(
    app: &mut App,
    player: Entity,
    what: (u16, u16),
    body: LyingBody,
) -> Result<(), Rejected> {
    act_throw(app, player, what, body).map(|_| ())
}

fn act_throw(
    app: &mut App,
    player: Entity,
    (slot, count): (u16, u16),
    body: LyingBody,
) -> Result<Acted, Rejected> {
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
            system.act(player, &action, &OpenScreen::default(), None, Some(body))
        })
        .unwrap()
}

pub(super) fn ticks(app: &mut App, count: u64) {
    for _ in 0..count {
        let now = app.world().resource::<WorldClock>().ticks();
        app.insert_resource(WorldClock::at(now + 1));
        app.update();
    }
}

pub(super) fn still(x: i32) -> LyingBody {
    LyingBody::still(SubBlockPos::new(x, 0, 16 * U))
}

/// `(slot, type, quantity)` in slot order.
pub(super) fn held(app: &App, player: Entity) -> Vec<(u16, String, u16)> {
    let inventory = app.world().get::<Inventory>(player).unwrap();
    let stacks = inventory.iter();
    stacks
        .map(|(slot, held)| (slot, held.name.clone(), held.quantity.get()))
        .collect()
}

/// `(chunk, type, quantity)` of all that lies somewhere, once the two that hold it agree.
pub(super) fn lying(app: &App) -> Vec<(ChunkPos, String, u16)> {
    let places = app.world().main_state::<Lying>().unwrap();
    let mut all = Vec::new();
    for (&chunk, here) in &app.world().main_state::<LyingStacks>().unwrap().0 {
        assert_eq!(places.len_in(chunk), here.iter().count());
        for (slot, id) in places.in_chunk(chunk) {
            let (lies, held) = (places.get(id).unwrap(), here.get(slot).unwrap());
            assert_eq!((lies.item, lies.count), (held.item, held.quantity));
            all.push((chunk, held.name.clone(), held.quantity.get()));
        }
    }
    all
}

/// What each stack that lies in the chunk of the tests came from, in the order of their slots.
pub(super) fn sources(app: &App) -> Vec<Option<LyingSource>> {
    let lying = app.world().main_state::<Lying>().unwrap();
    let there = lying.in_chunk(HERE);
    there.map(|(_, id)| lying.get(id).unwrap().source).collect()
}

pub(super) fn recorded(app: &App) -> Vec<ItemOp> {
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

#[derive(Resource, Default)]
struct Told(Vec<(Entity, String, u32, bool)>);

/// What scripts hear: each throw is told by its action, and a stack that fits in part as many as were taken. One that
/// waits for room is not told again at every tick.
#[test]
fn what_a_player_picks_up_is_told_with_how_many() {
    let mut app = game();
    app.init_resource::<Told>().add_observer(
        |used: On<'_, '_, GroundUsed>, mut told: ResMut<'_, Told>| {
            let what = &used.what;
            assert_eq!(what.cell, BlockPos::new(5, 0, 16));
            assert_eq!(what.source, Some(LyingSource::Player));
            told.0
                .push((used.player, what.item.clone(), what.count, used.thrown));
        },
    );
    let full = [(0, OTHER, 1), (1, BLOCK, 95), (2, OTHER, 1)];
    let player = join(&mut app, 1, 5 * U, &full);
    let thrower = join(&mut app, 2, 20 * U, &[(0, BLOCK, 9)]);
    throw(&mut app, thrower, (0, 9), still(5 * U)).unwrap();
    ticks(&mut app, 40);
    let part = (player, BLOCK.to_owned(), 4, false);
    assert_eq!(app.world().resource::<Told>().0, [part]);
}

/// What an action throws is said with the number of the stack that lies there.
#[test]
fn what_is_thrown_is_the_stack_that_lies_there() {
    let mut app = game();
    let player = join(&mut app, 1, 5 * U, &[(0, BLOCK, 10)]);
    let Ok(Acted::Threw(what)) = act_throw(&mut app, player, (0, 4), still(5 * U)) else {
        panic!("it is thrown");
    };
    assert_eq!((what.item.as_str(), what.count), (BLOCK, 4));
    let lies = app
        .world()
        .main_state::<Lying>()
        .unwrap()
        .get(what.id)
        .copied();
    assert_eq!(lies.map(|lies| lies.count.get()), Some(4));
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
fn one_that_holds_stacks_never_goes_and_comes_back_with_them() {
    let mut app = game();
    app.insert_resource(LyingLimits {
        lifetime: Some(3),
        ..LyingLimits::default()
    });
    let player = join(&mut app, 1, 5 * U, &[]);
    let thrower = join(&mut app, 2, 20 * U, &[]);
    let of = |item: u64, inside: Vec<StoredStack>| StoredStack {
        item: ItemId::new(item).unwrap(),
        name: BLOCK.to_owned(),
        quantity: NonZeroU16::MIN,
        slot: 0,
        wear: 0,
        data: None,
        inside,
    };
    let holder = of(7, vec![of(8, Vec::new())]);
    *app.world_mut().get_mut::<Inventory>(thrower).unwrap() = Inventory::from_stored(vec![holder]);
    throw(&mut app, thrower, (0, 1), still(25 * U)).unwrap();
    // Past its time, and long enough for others to pick it up.
    ticks(&mut app, TAKEN_AFTER);
    assert_eq!(lying(&app).len(), 1, "its time never ends");
    let there = SimPos(SubBlockPos::new(25 * U, 0, 16 * U));
    app.world_mut().entity_mut(player).insert(there);
    ticks(&mut app, 1);
    assert_eq!(lying(&app), []);
    let inventory = app.world().get::<Inventory>(player).unwrap();
    assert_eq!(inventory.inside_total(), 1);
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
    assert_eq!(sources(&app), [Some(LyingSource::Player); 2]);
}

/// One thrown beside one that something else left: nothing says any more where the items of the two came from.
#[test]
fn two_of_different_sources_that_become_one_have_none() {
    let mut app = game();
    let thrower = join(&mut app, 2, 25 * U, &[(0, BLOCK, 9)]);
    throw(&mut app, thrower, (0, 4), still(5 * U)).unwrap();
    ticks(&mut app, 40);
    let mut lying_there = app.world_mut().main_state_mut::<Lying>().unwrap();
    let (_, first) = lying_there.in_chunk(HERE).next().unwrap();
    lying_there.forget_source(first);
    throw(&mut app, thrower, (0, 5), still(5 * U + U / 4)).unwrap();
    ticks(&mut app, 40);
    assert_eq!(lying(&app), [(HERE, BLOCK.to_owned(), 9)]);
    assert_eq!(sources(&app), [None]);
}

/// A script said of one that no block gathers it: it is apart from one like it of which nobody said anything.
#[test]
fn two_of_which_a_script_said_otherwise_stay_apart() {
    let mut app = game();
    let thrower = join(&mut app, 2, 25 * U, &[(0, BLOCK, 9)]);
    throw(&mut app, thrower, (0, 4), still(5 * U)).unwrap();
    ticks(&mut app, 40);
    let (_, first) = (app
        .world()
        .main_state::<Lying>()
        .unwrap()
        .in_chunk(HERE)
        .next())
    .unwrap();
    let says = move |mut system: ItemSystem<'_, '_>| {
        let mut changes = Changes::default();
        assert!(system.say_gathered(&mut changes, 999, false).is_err());
        system.say_gathered(&mut changes, first.0, false).unwrap();
        system.commit(&mut changes).unwrap();
    };
    app.world_mut().run_system_once(says).unwrap();
    throw(&mut app, thrower, (0, 5), still(5 * U + U / 4)).unwrap();
    ticks(&mut app, 40);
    let mut all = lying(&app);
    all.sort();
    let of = |count| (HERE, BLOCK.to_owned(), count);
    assert_eq!(all, [of(4), of(5)]);
    // What is written of each.
    let lying = app.world().main_state::<Lying>().unwrap();
    let said = |id| lying.get(id).unwrap().place(0).gathered;
    let all = lying.in_chunk(HERE).map(|(_, id)| said(id));
    assert_eq!(all.collect::<Vec<_>>(), [Some(false), None]);
}

/// Read again, one keeps what a script said of it, over what its pack says of every other.
#[test]
fn one_read_again_keeps_what_a_script_said_of_it() {
    let mut app = game();
    packs_say(&mut app, "(gathered: Some(false))");
    let stored = |slot: u16, said| StoredLying {
        stack: StoredStack {
            item: ItemId::new(u64::from(slot) + 7).unwrap(),
            name: BLOCK.to_owned(),
            quantity: NonZeroU16::new(5).unwrap(),
            slot,
            wear: 0,
            data: None,
            inside: Vec::new(),
        },
        place: Some(LyingPlace {
            at: still(5 * U).at,
            left: None,
            gathered: said,
        }),
    };
    let stored = vec![
        stored(0, None),
        stored(1, Some(true)),
        stored(2, Some(false)),
    ];
    let reads = move |mut ground: Grounds<'_, '_>| {
        let mut floor = ground.open(RealmId::MAIN).unwrap();
        floor.found(HERE, stored.clone(), &ITEMS);
    };
    app.world_mut().run_system_once(reads).unwrap();
    let lying = app.world().main_state::<Lying>().unwrap();
    let is = |(_, id)| lying.get(id).unwrap().gathered.is_so();
    let all: Vec<bool> = lying.in_chunk(HERE).map(is).collect();
    assert_eq!(all, [false, true, false]);
}

/// Where one came from is not saved: read again, after a restart or once its chunk is back, nothing says it.
#[test]
fn one_read_again_has_no_source() {
    let mut app = game();
    let stack = StoredStack {
        item: ItemId::new(7).unwrap(),
        name: BLOCK.to_owned(),
        quantity: NonZeroU16::new(5).unwrap(),
        slot: 0,
        wear: 0,
        data: None,
        inside: Vec::new(),
    };
    let stored = StoredLying { stack, place: None };
    let reads = move |mut ground: Grounds<'_, '_>| {
        let mut floor = ground.open(RealmId::MAIN).unwrap();
        floor.found(HERE, vec![stored.clone()], &ITEMS);
    };
    app.world_mut().run_system_once(reads).unwrap();
    assert_eq!(lying(&app), [(HERE, BLOCK.to_owned(), 5)]);
    assert_eq!(sources(&app), [None]);
}

/// What a script makes lie, and what it takes out of an inventory: no player threw it.
#[test]
fn what_a_script_puts_there_comes_from_it() {
    let mut app = game();
    let player = join(&mut app, 1, 25 * U, &[(0, BLOCK, 5)]);
    let kind = ITEMS.id_of(OTHER).unwrap();
    let cell = BlockPos::new(5, 0, 5);
    let puts = move |mut system: ItemSystem<'_, '_>| {
        let mut changes = Changes::default();
        let system = &mut system;
        (system.drop_down(&mut changes, cell, (kind, 2), None)).unwrap();
        (system.eject_player(&mut changes, player, (0, 5), cell)).unwrap();
        system.commit(&mut changes).unwrap();
    };
    app.world_mut().run_system_once(puts).unwrap();
    assert_eq!(held(&app, player), []);
    assert_eq!(sources(&app), [Some(LyingSource::Script); 2]);
}

/// The dead had their things from anywhere: a script must not count them as gathered, nor as thrown.
#[test]
fn what_the_dead_leave_has_no_source() {
    let mut app = game();
    app.init_resource::<LyingRules>()
        .insert_main(DropsOnDeath(true));
    let player = join(&mut app, 1, 5 * U, &[(0, BLOCK, 5)]);
    let fell = (Dead::default(), Footing::default());
    app.world_mut().entity_mut(player).insert(fell);
    app.world_mut().run_system_once(leave_stacks).unwrap();
    assert_eq!(lying(&app), [(HERE, BLOCK.to_owned(), 5)]);
    assert_eq!(sources(&app), [None]);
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
    let places = app.world().main_state::<Lying>().unwrap();
    let (_, id) = places.in_chunk(beside).next().unwrap();
    let source = places.get(id).unwrap().source;
    assert_eq!(source, Some(LyingSource::Player), "it is the same one");
    let ops = recorded(&app);
    assert!(
        matches!(
            ops[..],
            [ItemOp::Move { .. }, ItemOp::Move { from, to }]
                if from.at.owner == ItemOwner::Lying(RealmId::MAIN, HERE) && to.owner == ItemOwner::Lying(RealmId::MAIN, beside)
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

/// Making room is work: a request that is wrong anyway has none done for it.
#[test]
fn a_wrong_throw_makes_no_room() {
    let mut app = game();
    app.insert_resource(LyingLimits {
        per_chunk: 2,
        ..LyingLimits::default()
    });
    let thrower = join(&mut app, 2, 25 * U, &[(0, BLOCK, 9), (1, OTHER, 2)]);
    throw(&mut app, thrower, (0, 1), still(2 * U)).unwrap();
    throw(&mut app, thrower, (0, 1), still(9 * U)).unwrap();
    let before = recorded(&app).len();
    let refused = throw(&mut app, thrower, (1, 3), still(5 * U));
    assert_eq!(refused, Err(Rejected::Invalid));
    assert_eq!((lying(&app).len(), recorded(&app).len()), (2, before));
    // A right one has: the two alike are one.
    throw(&mut app, thrower, (1, 2), still(5 * U)).unwrap();
    assert_eq!(lying(&app).len(), 2);
}

/// One above a chunk with no room falls into it once a stack there goes.
#[test]
fn one_over_a_full_chunk_falls_once_there_is_room() {
    let mut app = game();
    app.insert_resource(LyingLimits {
        per_chunk: 1,
        lifetime: Some(100),
        ..LyingLimits::default()
    });
    let mut world = app.world_mut().main_state_mut::<RealmBlocks>().unwrap();
    for x in [5, 9] {
        world.set_block(BlockPos::new(x, -1, 16), game_voxel::BlockId::AIR);
        let stone = BLOCKS.id_of("mossholm_survival:stone").unwrap();
        world.set_block(BlockPos::new(x, -3, 16), stone);
    }
    let thrower = join(&mut app, 2, 25 * U, &[(0, BLOCK, 9), (1, OTHER, 2)]);
    let half = U / 2;
    let over = |x| LyingBody::still(SubBlockPos::new(x * U + half, 0, 16 * U + half));
    let below = ChunkPos::new(0, -1, 0);
    throw(&mut app, thrower, (0, 9), over(5)).unwrap();
    ticks(&mut app, 60);
    assert_eq!(lying(&app), [(below, BLOCK.to_owned(), 9)]);
    throw(&mut app, thrower, (1, 2), over(9)).unwrap();
    ticks(&mut app, 30);
    let waits = [(below, BLOCK.to_owned(), 9), (HERE, OTHER.to_owned(), 2)];
    assert_eq!(lying(&app), waits);
    // The first one's time is over.
    ticks(&mut app, 20);
    assert_eq!(lying(&app), [(below, OTHER.to_owned(), 2)]);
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
    let left = app
        .world_mut()
        .main_state_mut::<Lying>()
        .unwrap()
        .unload(HERE);
    assert_eq!(left.len(), 1);
    let refused = throw(&mut app, thrower, (0, 5), still(5 * U));
    assert_eq!(refused, Err(Rejected::NoRoom));
    ticks(&mut app, 1);
    assert!(
        app.world()
            .main_state::<LyingStacks>()
            .unwrap()
            .0
            .is_empty()
    );
    // Back, in a server without a database: known to be empty.
    app.world_mut()
        .main_state_mut::<Lying>()
        .unwrap()
        .arrived(HERE);
    ticks(&mut app, 1);
    throw(&mut app, thrower, (0, 5), still(5 * U)).unwrap();
}

/// `BLOCK`, `OTHER` and a holder, `POUCH`, which collects the first alone, 10 at most.
fn with_pouch(app: &mut App) {
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES,
        tag_files: &[],
        item_files: &[],
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        mode_change_files: &[],
        hand_files: &[],
    };
    let pack = PackSource {
        dir: GAME_DIR,
        manifest: r#"(id: "mossholm_survival", version: "0.1.0", api_version: 1,
            depends: [(id: "mossholm", version: "*")])"#,
        block_files: &[],
        item_files: &[
            ("amethyst_block.ron", "()"),
            ("amber_lamp.ron", "()"),
            (
                "pouch.ron",
                r#"(holds: (slots: 1, per_slot: 10, collects: true,
                    accepts: ["mossholm_survival:amethyst_block"]))"#,
            ),
        ],
        ..engine
    };
    let loaded = load_packs(&[engine, pack]).unwrap();
    let holders = load_holders(&loaded, &ItemTags::default()).unwrap();
    app.insert_resource(Items(loaded.items))
        .insert_resource(Holders(Arc::new(holders)));
}

const POUCH: &str = "mossholm_survival:pouch";

/// How many are inside the stack of `player` in `slot`.
fn inside(app: &App, player: Entity, slot: u16) -> Vec<u16> {
    let inventory = app.world().get::<Inventory>(player).unwrap();
    let holder = inventory.get(slot).unwrap();
    let inside = holder.inside.as_deref().into_iter().flatten();
    inside.map(|(_, held)| held.quantity.get()).collect()
}

#[test]
fn what_is_picked_up_goes_into_what_collects_it_and_the_rest_in_the_inventory() {
    let mut app = game();
    with_pouch(&mut app);
    let player = join(&mut app, 1, 5 * U, &[(1, POUCH, 1)]);
    let thrower = join(&mut app, 2, 20 * U, &[(0, BLOCK, 25), (1, OTHER, 1)]);
    let number = app.world().get::<SessionPlayer>(player).unwrap().player;
    let before = app.world().get::<Inventory>(player).unwrap().revision();

    // All of it: only the player's holder changes, and the player waits for the write.
    throw(&mut app, thrower, (0, 4), still(5 * U)).unwrap();
    ticks(&mut app, TAKEN_AFTER);
    assert_eq!(inside(&app, player, 1), [4]);
    assert_eq!(held(&app, player), [(1, POUCH.to_owned(), 1)]);
    assert_eq!(lying(&app), []);
    assert!(matches!(
        recorded(&app)[..],
        [ItemOp::Split { .. }, ItemOp::Move { to, .. }] if matches!(to.owner, ItemOwner::Item(_))
    ));
    let saves = app.world().resource::<ChunkSaves>();
    assert!(saves.is_player_unconfirmed(number));
    let after = app.world().get::<Inventory>(player).unwrap().revision();
    assert_ne!(before, after, "what did not fit is tried again");

    // Past what it holds, the rest goes in the hand's slot; what it does not accept, all of it.
    throw(&mut app, thrower, (0, 9), still(5 * U)).unwrap();
    ticks(&mut app, TAKEN_AFTER);
    assert_eq!(inside(&app, player, 1), [10]);
    throw(&mut app, thrower, (1, 1), still(5 * U)).unwrap();
    ticks(&mut app, TAKEN_AFTER);
    let pouch = (1, POUCH.to_owned(), 1);
    let in_slots = [(0, BLOCK.to_owned(), 3), pouch, (2, OTHER.to_owned(), 1)];
    assert_eq!(held(&app, player), in_slots);
    assert_eq!(lying(&app), []);
}

/// What the shipped packs say of what destroys stacks, and of `item`, which is `lies`.
pub(super) fn packs_say(app: &mut App, lies: &str) {
    let loaded = game_content::test_support::shipped();
    let manifest = parse_manifest(GAME_MANIFEST).unwrap();
    let source = HarmSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_HARM_FILES,
    };
    let harms = load_harms(&[source], &loaded).unwrap();
    let touch = TouchRules::new(&loaded.rules.touch, &harms, &BLOCKS);
    let items =
        game_content::items::LyingItems::of([(BLOCK.to_owned(), ron::from_str(lies).unwrap())]);
    app.insert_resource(LyingRules::new(Arc::new(touch), &items));
}

/// What the game always did, for the items whose pack says nothing.
#[test]
fn an_item_that_says_nothing_is_picked_up_as_ever() {
    let says_nothing = Taking {
        after: TAKEN_AFTER,
        thrower_after: TAKEN_BACK_AFTER,
        within: U,
        gathered: true,
    };
    let rules = LyingRules::default();
    assert_eq!(rules.taking(BLOCK), says_nothing);
    assert_eq!(rules.furthest(), U);
    let mut app = game();
    packs_say(&mut app, "(lasts: Some(Forever))");
    let rules = app.world().resource::<LyingRules>();
    assert_eq!(rules.taking(BLOCK), says_nothing);
    assert_eq!(rules.furthest(), U);
}

#[test]
fn an_item_says_when_it_is_picked_up_and_how_much_longer_its_thrower_waits() {
    let mut app = game();
    packs_say(
        &mut app,
        "(taken_after_s: Some(0.1), thrower_waits_s: Some(0.2))",
    );
    let thrower = join(&mut app, 1, 5 * U, &[(0, BLOCK, 9), (1, OTHER, 1)]);
    throw(&mut app, thrower, (0, 9), still(5 * U)).unwrap();
    throw(&mut app, thrower, (1, 1), still(5 * U)).unwrap();
    ticks(&mut app, 8);
    assert_eq!(held(&app, thrower), []);
    ticks(&mut app, 1);
    assert_eq!(held(&app, thrower), [(0, BLOCK.to_owned(), 9)]);
    // Another player waits for the first of the two times alone; the other item has its own.
    let other = join(&mut app, 2, 25 * U, &[]);
    throw(&mut app, thrower, (0, 9), still(25 * U)).unwrap();
    ticks(&mut app, 2);
    assert_eq!(held(&app, other), []);
    ticks(&mut app, 1);
    assert_eq!(held(&app, other), [(0, BLOCK.to_owned(), 9)]);
    assert_eq!(lying(&app), [(HERE, OTHER.to_owned(), 1)]);
}

#[test]
fn an_item_picked_up_at_once_waits_for_nobody() {
    let mut app = game();
    packs_say(&mut app, "(taken_after_s: Some(0))");
    let player = join(&mut app, 1, 5 * U, &[]);
    let thrower = join(&mut app, 2, 20 * U, &[(0, BLOCK, 9)]);
    throw(&mut app, thrower, (0, 9), still(5 * U)).unwrap();
    app.update();
    assert_eq!(held(&app, player), [(0, BLOCK.to_owned(), 9)]);
}

/// Each stack is judged by its own item, those that lie beside it included.
#[test]
fn an_item_says_from_how_far_it_is_picked_up() {
    for (lies, comes) in [
        ("()", false),
        ("(taken_within: Some(3))", true),
        ("(taken_within: Some(0))", false),
    ] {
        let mut app = game();
        packs_say(&mut app, lies);
        let player = join(&mut app, 1, 5 * U, &[]);
        let thrower = join(&mut app, 2, 25 * U, &[(0, BLOCK, 9), (1, OTHER, 1)]);
        throw(&mut app, thrower, (0, 9), still(8 * U)).unwrap();
        throw(&mut app, thrower, (1, 1), still(8 * U)).unwrap();
        ticks(&mut app, TAKEN_AFTER);
        let has: &[(u16, String, u16)] = &[(0, BLOCK.to_owned(), 9)];
        let has = if comes { has } else { &[] };
        assert_eq!(held(&app, player), has, "{lies}");
        assert_eq!(lying(&app).len(), 2 - has.len(), "{lies}");
    }
    // One that says 0 is picked up only by who touches it.
    for (lies, comes) in [("()", true), ("(taken_within: Some(0))", false)] {
        let mut app = game();
        packs_say(&mut app, lies);
        let player = join(&mut app, 1, 5 * U, &[]);
        let thrower = join(&mut app, 2, 25 * U, &[(0, BLOCK, 9)]);
        throw(&mut app, thrower, (0, 9), still(6 * U)).unwrap();
        ticks(&mut app, TAKEN_AFTER);
        assert_eq!(!held(&app, player).is_empty(), comes, "{lies}");
    }
}

/// Past what is picked up by walking over it, a wall or a floor on the way keeps a stack where it is, until it is gone.
#[test]
fn what_lies_behind_a_wall_or_under_a_floor_is_not_picked_up() {
    let stone = BLOCKS.id_of("mossholm_survival:stone").unwrap();
    // On both sides of the line, which runs along the edge of two rows of cells.
    let rows = |x, y| [BlockPos::new(x, y, 15), BlockPos::new(x, y, 16)];
    let wall = [rows(6, 0), rows(6, 1)].concat();
    let floor = [rows(4, -1), rows(5, -1)].concat();
    let below = [rows(4, -3), rows(5, -3)].concat();
    let under = LyingBody::still(SubBlockPos::new(5 * U, -2 * U, 16 * U));
    for (hides, body) in [(wall, still(8 * U)), (floor, under)] {
        let mut app = game();
        packs_say(&mut app, "(taken_within: Some(4))");
        let set = |app: &mut App, cells: &[BlockPos], block| {
            let mut world = app.world_mut().main_state_mut::<RealmBlocks>().unwrap();
            for &cell in cells {
                world.set_block(cell, block);
            }
        };
        set(&mut app, &below, stone);
        set(&mut app, &hides, stone);
        let player = join(&mut app, 1, 5 * U, &[]);
        let thrower = join(&mut app, 2, 25 * U, &[(0, BLOCK, 9)]);
        throw(&mut app, thrower, (0, 9), body).unwrap();
        ticks(&mut app, 60);
        assert_eq!(held(&app, player), [], "{body:?}");
        set(&mut app, &hides, game_voxel::BlockId::AIR);
        ticks(&mut app, LOOKED_AGAIN);
        assert_eq!(held(&app, player), [(0, BLOCK.to_owned(), 9)], "{body:?}");
    }
}

/// As near as any stack was ever picked up, nothing is asked of the way, whatever its item says.
#[test]
fn a_stack_walked_over_is_picked_up_whatever_is_between() {
    let stone = BLOCKS.id_of("mossholm_survival:stone").unwrap();
    for lies in ["()", "(taken_within: Some(4))"] {
        let mut app = game();
        packs_say(&mut app, lies);
        let mut world = app.world_mut().main_state_mut::<RealmBlocks>().unwrap();
        for z in 15..=16 {
            world.set_block(BlockPos::new(5, 0, z), stone);
        }
        let player = join(&mut app, 1, 5 * U, &[]);
        let thrower = join(&mut app, 2, 25 * U, &[(0, BLOCK, 9)]);
        throw(&mut app, thrower, (0, 9), still(6 * U + U / 4)).unwrap();
        ticks(&mut app, TAKEN_AFTER);
        assert_eq!(held(&app, player), [(0, BLOCK.to_owned(), 9)], "{lies}");
    }
}

/// A stack over the floor beside the one that lies at 5: it falls, and joins it as it comes to rest.
fn beside() -> LyingBody {
    LyingBody::still(SubBlockPos::new(5 * U + U / 4, U, 16 * U))
}

/// What is thrown onto a pile is not had sooner for it, neither by others nor by who threw it.
#[test]
fn a_pile_waits_as_long_as_the_last_that_joined_it() {
    for (lies, near, waits) in [
        ("(taken_after_s: Some(3))", 1, 90),
        ("(thrower_waits_s: Some(3))", 2, 15 + 90),
    ] {
        let mut app = game();
        packs_say(&mut app, lies);
        let at = |number| if number == near { 5 * U } else { 25 * U };
        let other = join(&mut app, 1, at(1), &[]);
        let thrower = join(&mut app, 2, at(2), &[(0, BLOCK, 9)]);
        let taker = if near == 1 { other } else { thrower };
        throw(&mut app, thrower, (0, 4), still(5 * U)).unwrap();
        ticks(&mut app, 50);
        throw(&mut app, thrower, (0, 5), beside()).unwrap();
        ticks(&mut app, waits - 1);
        assert_eq!(lying(&app), [(HERE, BLOCK.to_owned(), 9)], "{lies}");
        ticks(&mut app, 1);
        assert_eq!(held(&app, taker), [(0, BLOCK.to_owned(), 9)], "{lies}");
        assert_eq!(lying(&app), [], "{lies}");
    }
}

/// One stack remembers one thrower: what two players throw while both still wait stays apart, and what is thrown once the
/// first may have its own back joins it.
#[test]
fn what_two_players_have_just_thrown_stays_apart() {
    for (apart, stacks) in [(1, 2), (TAKEN_BACK_AFTER, 1)] {
        let mut app = game();
        let one = join(&mut app, 1, 20 * U, &[(0, BLOCK, 4)]);
        let two = join(&mut app, 2, 25 * U, &[(0, BLOCK, 5)]);
        throw(&mut app, one, (0, 4), still(5 * U)).unwrap();
        ticks(&mut app, apart);
        throw(&mut app, two, (0, 5), beside()).unwrap();
        ticks(&mut app, 40);
        assert_eq!(lying(&app).len(), stacks, "{apart}");
    }
}

/// Lava one cell deep in the middle of the floor, from `x` 10 to 13.
fn lava(app: &mut App) {
    let main = entity_of(app.world(), RealmId::MAIN).unwrap();
    lava_of(app, main);
}

/// [`lava`] in the realm of that entity.
fn lava_of(app: &mut App, realm: Entity) {
    let lava = BLOCKS.type_of("mossholm_survival:lava").unwrap();
    let lava = BLOCKS.default_state(lava).unwrap();
    let mut world = app.world_mut().get_mut::<RealmBlocks>(realm).unwrap();
    for z in 8..24 {
        for x in 10..14 {
            let cell = BlockPos::new(x, -1, z);
            world.set_block(cell, game_voxel::BlockId::AIR);
            world.set_fluid(cell, lava);
        }
    }
}

#[test]
fn what_burns_goes_and_what_survives_it_stays() {
    for (lies, stays) in [("()", false), (SURVIVES, true)] {
        let mut app = game();
        lava(&mut app);
        packs_say(&mut app, lies);
        let thrower = join(&mut app, 2, 25 * U, &[(0, BLOCK, 9)]);
        throw(&mut app, thrower, (0, 9), still(12 * U)).unwrap();
        ticks(&mut app, 60);
        assert_eq!(lying(&app).len(), usize::from(stays), "{lies}");
        let gone = matches!(recorded(&app).last(), Some(ItemOp::Destroy { .. }));
        assert_eq!(gone, !stays, "{lies}");
    }
}

const SURVIVES: &str = r#"(survives: ["mossholm_survival:burn"])"#;

#[test]
fn an_item_says_how_long_it_lies() {
    let mut app = game();
    packs_say(&mut app, "(lasts: Some(S(2)))");
    let thrower = join(&mut app, 2, 25 * U, &[(0, BLOCK, 9), (1, OTHER, 1)]);
    throw(&mut app, thrower, (0, 9), still(5 * U)).unwrap();
    throw(&mut app, thrower, (1, 1), still(8 * U)).unwrap();
    ticks(&mut app, 59);
    assert_eq!(lying(&app).len(), 2);
    ticks(&mut app, 1);
    assert_eq!(lying(&app), [(HERE, OTHER.to_owned(), 1)]);
}

/// [`game`], where who dies leaves what they held.
pub(super) fn deadly() -> App {
    let mut app = game();
    lava(&mut app);
    packs_say(&mut app, "()");
    app.insert_main(DropsOnDeath(true));
    app.add_systems(Update, (remember_footing, leave_stacks).chain().before(lie));
    app
}

fn put(app: &mut App, player: Entity, x: i32, on_ground: bool) {
    let mut player = app.world_mut().entity_mut(player);
    player.insert((
        SimPos(SubBlockPos::new(
            x,
            if on_ground { 0 } else { -U / 2 },
            16 * U,
        )),
        MoveState {
            on_ground,
            ..MoveState::default()
        },
    ));
}

#[test]
fn who_dies_leaves_all_they_held_where_they_died() {
    let mut app = deadly();
    let player = join(&mut app, 1, 5 * U, &[(0, BLOCK, 9), (2, OTHER, 2)]);
    ticks(&mut app, 3);
    assert_eq!(lying(&app), []);
    app.world_mut().entity_mut(player).insert(Dead::default());
    ticks(&mut app, 1);
    assert_eq!(held(&app, player), []);
    assert_eq!(
        lying(&app),
        [(HERE, BLOCK.to_owned(), 9), (HERE, OTHER.to_owned(), 2)]
    );
    let ops = recorded(&app).len();
    ticks(&mut app, 60);
    assert_eq!(recorded(&app).len(), ops, "once");
    let places = app.world().main_state::<Lying>().unwrap();
    for (_, id) in places.in_chunk(HERE) {
        let lies = places.get(id).unwrap();
        assert!(places.is_still(id));
        assert!((lies.body.at.x - 5 * U).abs() < 2 * U, "{lies:?}");
        assert_eq!(
            lies.left(app.world().resource::<WorldClock>().ticks()),
            Some(1800 * 30 - 60)
        );
    }
}

/// In lava, all is where they last stood; without such a place it stays with them.
#[test]
fn who_dies_in_what_destroys_leaves_all_where_they_stood() {
    let mut app = deadly();
    let stood = join(&mut app, 1, 5 * U, &[(0, BLOCK, 9)]);
    let fell = join(&mut app, 2, 12 * U, &[(0, BLOCK, 5)]);
    put(&mut app, stood, 9 * U, true);
    put(&mut app, fell, 12 * U, false);
    ticks(&mut app, 1);
    put(&mut app, stood, 12 * U, false);
    ticks(&mut app, 1);
    for player in [stood, fell] {
        app.world_mut().entity_mut(player).insert(Dead::default());
    }
    ticks(&mut app, 30);
    assert_eq!(lying(&app), [(HERE, BLOCK.to_owned(), 9)]);
    let places = app.world().main_state::<Lying>().unwrap();
    let (_, id) = places.in_chunk(HERE).next().unwrap();
    assert_eq!(places.get(id).unwrap().body.at.x, 9 * U);
    assert_eq!(held(&app, fell), [(0, BLOCK.to_owned(), 5)]);
}

/// Each realm says what becomes of what the dead held, and where one stood in another realm is no place in this one.
#[test]
fn who_dies_leaves_all_where_their_realm_says_so() {
    let mut app = deadly();
    let (number, realm) = other_realm(&mut app);
    app.world_mut()
        .entity_mut(realm)
        .insert(DropsOnDeath(false));
    let keeps = join(&mut app, 1, 5 * U, &[(0, BLOCK, 9)]);
    app.world_mut().entity_mut(keeps).insert(InRealm(number));
    app.world_mut().entity_mut(keeps).insert(Dead::default());
    ticks(&mut app, 3);
    assert_eq!(held(&app, keeps), [(0, BLOCK.to_owned(), 9)]);

    // It stood in the main realm, and falls in lava as soon as it is in the other one.
    app.world_mut().entity_mut(realm).insert(DropsOnDeath(true));
    lava_of(&mut app, realm);
    let passed = join(&mut app, 2, 5 * U, &[(0, BLOCK, 4)]);
    put(&mut app, passed, 9 * U, true);
    ticks(&mut app, 1);
    put(&mut app, passed, 12 * U, false);
    let mut player = app.world_mut().entity_mut(passed);
    player.insert((InRealm(number), Dead::default()));
    ticks(&mut app, 3);
    assert_eq!(held(&app, passed), [(0, BLOCK.to_owned(), 4)]);
    assert_eq!(lying(&app), []);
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
            let mut ids: Vec<ItemId> = (app.world().main_state::<LyingStacks>().unwrap().0.values())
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

/// Two alike two blocks apart become one where nothing is between them, and stay two on each side of a wall.
#[test]
fn one_that_joins_from_afar_goes_through_no_wall() {
    let lie_apart = |wall: bool| {
        let mut app = game();
        packs_say(&mut app, "(joins_within: Some(2))");
        if wall {
            let stone = BLOCKS.id_of("mossholm_survival:stone").unwrap();
            let mut world = app.world_mut().main_state_mut::<RealmBlocks>().unwrap();
            for y in 0..3 {
                for z in 0..32 {
                    world.set_block(BlockPos::new(11, y, z), stone);
                }
            }
        }
        let player = join(&mut app, 1, 25 * U, &[(0, BLOCK, 9)]);
        for x in [10, 12] {
            throw(&mut app, player, (0, 1), still(x * U + U / 2)).unwrap();
        }
        ticks(&mut app, 10);
        lying(&app).len()
    };
    assert_eq!(lie_apart(false), 1);
    assert_eq!(lie_apart(true), 2);
}

/// The number and the entity of a second realm, whose blocks are those of [`game`] and where nothing lies.
pub(super) fn other_realm(app: &mut App) -> (RealmId, Entity) {
    let number = RealmId::new(3).unwrap();
    let mut alike = game();
    let land = (
        alike.take_main::<RealmBlocks>(),
        alike.take_main::<ChunkHolders>(),
    );
    let realm = open_realm(app.world_mut(), number);
    app.world_mut().entity_mut(realm).insert(land);
    (number, realm)
}

/// Two players stand at one place of two realms: what is thrown there in the realm of one is not before the other.
#[test]
fn what_is_thrown_lies_in_the_realm_of_its_player() {
    let mut app = game();
    let (number, realm) = other_realm(&mut app);
    let here = join(&mut app, 1, 5 * U, &[]);
    let there = join(&mut app, 2, 5 * U, &[]);
    let thrower = join(&mut app, 3, 20 * U, &[(0, BLOCK, 4)]);
    for player in [there, thrower] {
        app.world_mut().entity_mut(player).insert(InRealm(number));
    }
    throw(&mut app, thrower, (0, 4), still(5 * U)).unwrap();
    assert_eq!(lying(&app), []);
    let lies = app.world().get::<Lying>(realm).unwrap();
    assert_eq!(lies.len_in(HERE), 1);
    let lies_at = ItemOwner::Lying(number, HERE);
    assert!(matches!(
        recorded(&app)[..],
        [ItemOp::Move { to, .. }] if to.owner == lies_at
    ));
    ticks(&mut app, TAKEN_AFTER);
    assert_eq!(held(&app, there), [(0, BLOCK.to_owned(), 4)]);
    assert_eq!(held(&app, here), []);
    assert!(matches!(
        recorded(&app)[..],
        [_, ItemOp::Move { from, .. }] if from.at.owner == lies_at
    ));
}

/// One falls in each realm and a tick moves one: each has its turn.
#[test]
fn the_realms_share_the_stacks_moved_in_a_tick() {
    let mut app = game();
    app.insert_resource(LyingLimits {
        moved_per_tick: 1,
        ..LyingLimits::default()
    });
    let (number, realm) = other_realm(&mut app);
    let players = [1, 2].map(|who| join(&mut app, who, 40 * U, &[(0, BLOCK, 1)]));
    app.world_mut()
        .entity_mut(players[1])
        .insert(InRealm(number));
    let up = LyingBody::still(SubBlockPos::new(5 * U, 20 * U, 16 * U));
    for player in players {
        throw(&mut app, player, (0, 1), up).unwrap();
    }
    let moved = |app: &App| {
        let world = app.world();
        let all = [world.main_state::<Lying>(), world.get::<Lying>(realm)];
        let of = |lying: Option<&Lying>| {
            let lying = lying.unwrap();
            let (_, id) = lying.in_chunk(HERE).next().unwrap();
            lying.get(id).unwrap().body != up
        };
        all.map(of).into_iter().filter(|&moved| moved).count()
    };
    assert_eq!(moved(&app), 0);
    ticks(&mut app, 1);
    assert_eq!(moved(&app), 1);
    ticks(&mut app, 1);
    assert_eq!(moved(&app), 2);
}
