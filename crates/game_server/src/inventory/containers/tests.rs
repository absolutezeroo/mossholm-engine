//! A container from its use to its closing, without a network nor a database: opened, filled
//! and emptied through slot actions, held against breaking until it is read, closed once out
//! of reach.

use crate::realm::{InRealm, MainState as _, RealmBlocks, open_realm};
use std::num::NonZeroU16;
use std::sync::Arc;

use game_persistence::{PlayerSession, RealmId, StoredStack};
use game_protocol::{Container, ItemId, PlayerId, Seen, SlotAction, SlotRef};
use game_sim::{Blocks, Bodies, Items, SimPos, Tick, VoxelWorld};
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS, SubBlockPos};

use super::*;
use crate::edit::{Ask, EditHolds, EditJudge, Judge, Moving};
use crate::inventory::requests::{ContainerUsed, UiRequest, UiRequests, apply_ui_requests};
use crate::inventory::{InventoryLimits, ItemIds, SlotActionLimits};
use crate::session::SessionPlayer;
use crate::world::ChunkSaves;

const CHEST: &str = "mossholm_survival:chest";
const BLOCK: &str = "mossholm_survival:amethyst_block";

fn feet(x: i32) -> SimPos {
    let half = SUB_BLOCK_UNITS / 2;
    SimPos(SubBlockPos::new(
        x * SUB_BLOCK_UNITS + half,
        SUB_BLOCK_UNITS,
        half,
    ))
}

/// A server's part that keeps containers, a chest two blocks from a player holding ten blocks.
fn app() -> (App, Entity, BlockId, BlockPos) {
    let shipped = game_content::test_support::shipped();
    let chest = shipped.registry.id_of(CHEST).expect("the shipped chest");
    let cell = BlockPos::new(2, 1, 0);
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::Uniform(BlockId::AIR));
    world.set_block(cell, chest).expect("in the loaded chunk");
    let mut app = App::new();
    app.insert_resource(BlockContainers(Arc::new(shipped.rules.containers.clone())))
        .insert_resource(PackScreens {
            inventory: shipped.screens.number_of("mossholm_survival:inventory"),
            defs: shipped.screens,
        })
        .insert_resource(Blocks(shipped.registry))
        .insert_resource(Items(shipped.items))
        .insert_resource(Bodies::default())
        .insert_main(RealmBlocks(world))
        .insert_resource(ItemIds::default())
        .insert_resource(InventoryLimits {
            slots: 36,
            ..InventoryLimits::default()
        })
        .insert_resource(SlotActionLimits {
            burst: 8,
            refill_ticks: 1,
        })
        .init_resource::<ChunkSaves>()
        .init_resource::<Tick>()
        .init_main::<EditHolds>()
        .init_main::<Containers>()
        .init_resource::<ContainerBlocks>()
        .init_resource::<crate::screens::Lists>()
        .add_systems(
            Update,
            (follow_content, serve_containers, apply_ui_requests).chain(),
        );
    let session = SessionPlayer {
        player: PlayerId::new(1).unwrap(),
        session: PlayerSession::FIRST,
    };
    let inventory = Inventory::from_stored(vec![StoredStack {
        item: ItemId::new(1).unwrap(),
        name: BLOCK.to_owned(),
        quantity: NonZeroU16::new(10).unwrap(),
        slot: 0,
        wear: 0,
        data: None,
        inside: Vec::new(),
    }]);
    let player = app.world_mut().spawn((session, inventory, feet(0))).id();
    app.update();
    (app, player, chest, cell)
}

fn used(app: &mut App, player: Entity, cell: BlockPos) {
    let mut holds = app.world_mut().main_state_mut::<EditHolds>().unwrap();
    holds.used.push((player, cell));
    app.update();
}

fn open(app: &App, player: Entity) -> Option<(u16, BlockPos)> {
    app.world()
        .get::<ScreenSession>(player)
        .unwrap()
        .container()
}

/// The whole stack of one side moved to `to`.
fn moved(app: &mut App, player: Entity, from: SlotRef, to: SlotRef) {
    let inventory = match from.container {
        Container::Player => app.world().get::<Inventory>(player).unwrap(),
        Container::Screen { .. } => {
            let (_, cell) = open(app, player).expect("open");
            app.world()
                .main_state::<Containers>()
                .unwrap()
                .get(cell)
                .expect("read")
        }
    };
    let (_, stack) = inventory
        .iter()
        .find(|&(slot, _)| slot == from.slot)
        .expect("a stack there");
    let action = SlotAction::Move {
        from: Seen {
            at: from,
            item: stack.item,
            count: stack.quantity,
            revision: inventory.revision(),
        },
        to,
        count: stack.quantity,
    };
    app.world_mut()
        .get_mut::<UiRequests>(player)
        .unwrap()
        .push(UiRequest::Slot(action));
    app.update();
}

fn may_break(app: &mut App, chest: BlockId, cell: BlockPos) -> bool {
    let mut holds = app.world_mut().main_state_mut::<EditHolds>().unwrap();
    holds.may_break(chest, cell)
}

#[test]
fn a_chest_used_opens_and_takes_stacks_and_is_held_until_it_is_read() {
    let (mut app, player, chest, cell) = app();
    // Not read yet: it stays.
    assert!(!may_break(&mut app, chest, cell));
    used(&mut app, player, cell);
    let (session, at) = open(&app, player).expect("opened");
    assert_eq!(at, cell);
    assert!(may_break(&mut app, chest, cell), "read");

    let mine = SlotRef {
        container: Container::Player,
        slot: 0,
    };
    let theirs = SlotRef {
        container: Container::Screen { session },
        slot: 3,
    };
    moved(&mut app, player, mine, theirs);
    let held = app
        .world()
        .main_state::<Containers>()
        .unwrap()
        .get(cell)
        .unwrap();
    let slots: Vec<u16> = held.iter().map(|(slot, _)| slot).collect();
    assert_eq!(slots, [3]);
    assert_eq!(
        app.world().get::<Inventory>(player).unwrap().iter().count(),
        0
    );
    assert!(may_break(&mut app, chest, cell), "its stack comes out");

    moved(&mut app, player, theirs, mine);
    assert!(may_break(&mut app, chest, cell), "emptied");
}

#[test]
fn a_chest_closes_out_of_reach_and_with_its_block() {
    let (mut app, player, _, cell) = app();
    used(&mut app, player, cell);
    assert!(open(&app, player).is_some());
    *app.world_mut().get_mut::<SimPos>(player).unwrap() = feet(20);
    app.update();
    assert_eq!(open(&app, player), None);
    // Used from too far, it does not open.
    used(&mut app, player, cell);
    assert_eq!(open(&app, player), None);

    *app.world_mut().get_mut::<SimPos>(player).unwrap() = feet(0);
    used(&mut app, player, cell);
    assert!(open(&app, player).is_some());
    app.world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap()
        .set_block(cell, BlockId::AIR);
    app.update();
    assert_eq!(open(&app, player), None);
}

/// A container still being read does not keep the open one in place.
#[test]
fn an_open_chest_is_checked_while_another_is_read() {
    let (mut app, player, chest, cell) = app();
    used(&mut app, player, cell);
    let other = BlockPos::new(0, 1, 2);
    app.world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap()
        .set_block(other, chest);
    // Held and not pending: its read never answers.
    app.world_mut()
        .main_state_mut::<Containers>()
        .unwrap()
        .held
        .insert(other, Stored::Ask);
    used(&mut app, player, other);
    assert_eq!(open(&app, player).map(|(_, at)| at), Some(cell));
    app.world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap()
        .set_block(cell, BlockId::AIR);
    app.update();
    assert_eq!(open(&app, player), None);
    let session = app.world().get::<ScreenSession>(player).unwrap();
    assert_eq!(session.opening(), Some(other), "still waited for");
}

#[derive(Resource, Default)]
struct Told(Vec<(String, u32, bool)>);

#[test]
fn what_a_player_moves_in_and_out_is_told_once_an_item() {
    let (mut app, player, _, cell) = app();
    app.init_resource::<Told>().add_observer(
        |used: On<'_, '_, ContainerUsed>, mut told: ResMut<'_, Told>| {
            told.0.push((used.item.clone(), used.count, used.put));
        },
    );
    used(&mut app, player, cell);
    let (number, _) = open(&app, player).expect("open");
    let own = SlotRef {
        container: Container::Player,
        slot: 0,
    };
    let theirs = SlotRef {
        container: Container::Screen { session: number },
        slot: 0,
    };
    moved(&mut app, player, own, theirs);
    moved(&mut app, player, theirs, SlotRef { slot: 1, ..theirs });
    moved(&mut app, player, SlotRef { slot: 1, ..theirs }, own);
    let told = &app.world().resource::<Told>().0;
    let put = (BLOCK.to_owned(), 10, true);
    assert_eq!(told, &[put, (BLOCK.to_owned(), 10, false)]);
}

/// Lets nothing be taken out, and says nothing of edits.
struct Keeps;

impl Judge for Keeps {
    fn allows(&mut self, _: &mut VoxelWorld, _: &Ask) -> bool {
        true
    }

    fn lets_move(&mut self, _: &mut VoxelWorld, moving: &Moving<'_>) -> bool {
        moving.put
    }
}

#[test]
fn what_a_mod_refuses_stays_where_it_was() {
    let (mut app, player, _, cell) = app();
    app.insert_resource(EditJudge(Some(Box::new(Keeps))));
    used(&mut app, player, cell);
    let (number, _) = open(&app, player).expect("open");
    let own = SlotRef {
        container: Container::Player,
        slot: 0,
    };
    let theirs = SlotRef {
        container: Container::Screen { session: number },
        slot: 0,
    };
    moved(&mut app, player, own, theirs);
    let held = |app: &App| {
        let containers = app.world().main_state::<Containers>().unwrap();
        let stacks = containers.get(cell).expect("read").iter();
        stacks
            .map(|(slot, stack)| (slot, stack.quantity.get()))
            .collect::<Vec<_>>()
    };
    assert_eq!(held(&app), [(0, 10)]);
    // Back out, and within: both take from a slot.
    moved(&mut app, player, theirs, own);
    moved(&mut app, player, theirs, SlotRef { slot: 1, ..theirs });
    assert_eq!(held(&app), [(0, 10)]);
}

/// How many of [`BLOCK`] the chest of `cell` holds, then each of `players`.
fn shared_out(app: &App, cell: BlockPos, players: &[Entity]) -> Vec<u16> {
    let count = |held: &Inventory| held.iter().map(|(_, stack)| stack.quantity.get()).sum();
    let chest = app.world().main_state::<Containers>().unwrap().get(cell);
    let of = |player: &Entity| app.world().get::<Inventory>(*player).map_or(0, count);
    std::iter::once(chest.map_or(0, count))
        .chain(players.iter().map(of))
        .collect()
}

/// The stack of `cell` taken by two players who both saw it there, in one tick: one has it, the other is refused,
/// and none is made. The dead take nothing, whatever they have open.
#[test]
fn one_stack_asked_twice_goes_to_one_and_none_to_the_dead() {
    let (mut app, first, _, cell) = app();
    let session = SessionPlayer {
        player: PlayerId::new(2).unwrap(),
        session: PlayerSession::FIRST,
    };
    let second = (app.world_mut())
        .spawn((session, Inventory::from_stored(Vec::new()), feet(0)))
        .id();
    app.update();
    let players = [first, second];
    for player in players {
        used(&mut app, player, cell);
    }
    let there = |app: &App, player| SlotRef {
        container: Container::Screen {
            session: open(app, player).expect("open").0,
        },
        slot: 0,
    };
    let own = SlotRef {
        container: Container::Player,
        slot: 0,
    };
    let to = there(&app, first);
    moved(&mut app, first, own, to);
    assert_eq!(shared_out(&app, cell, &players), [10, 0, 0]);

    let take = |app: &mut App, player: Entity| {
        let held = app
            .world()
            .main_state::<Containers>()
            .unwrap()
            .get(cell)
            .unwrap();
        let (_, stack) = held.iter().next().expect("the stack");
        let action = SlotAction::Move {
            from: Seen {
                at: there(app, player),
                item: stack.item,
                count: stack.quantity,
                revision: held.revision(),
            },
            to: own,
            count: stack.quantity,
        };
        let mut requests = app.world_mut().get_mut::<UiRequests>(player).unwrap();
        requests.push(UiRequest::Slot(action));
    };
    let refused =
        |app: &App| players.map(|player| app.world().get::<UiRequests>(player).unwrap().refused);
    app.world_mut()
        .entity_mut(first)
        .insert(crate::gauges::Dead::default());
    take(&mut app, first);
    app.update();
    assert_eq!(shared_out(&app, cell, &players), [10, 0, 0]);
    assert_eq!(refused(&app), [1, 0]);

    app.world_mut()
        .entity_mut(first)
        .remove::<crate::gauges::Dead>();
    for player in players {
        take(&mut app, player);
    }
    app.update();
    let [chest, one, other] = shared_out(&app, cell, &players)[..] else {
        panic!("three to count");
    };
    assert_eq!((chest, one + other, one * other), (0, 10, 0));
    assert_eq!(refused(&app).iter().sum::<u32>(), 2, "the late one");
}

/// What opens a screen that shows nothing of the block: here the one of the inventory, at a lamp.
fn at_a_lamp() -> (App, Entity, BlockPos) {
    let (mut app, player, _, cell) = app();
    let blocks = app.world().resource::<Blocks>();
    let lamp = blocks
        .type_of("mossholm_survival:amber_lamp")
        .and_then(|lamp| blocks.default_state(lamp))
        .expect("the shipped lamp");
    let opens = [(
        "mossholm_survival:amber_lamp".to_owned(),
        "mossholm_survival:inventory".to_owned(),
    )];
    app.insert_resource(BlockScreens(Arc::new(opens.into())));
    let mut world = app.world_mut().main_state_mut::<RealmBlocks>().unwrap();
    world.set_block(cell, lamp).expect("in the loaded chunk");
    app.update();
    (app, player, cell)
}

fn shown(app: &App, player: Entity) -> Option<u16> {
    app.world().get::<ScreenSession>(player).unwrap().current()
}

#[test]
fn a_block_that_opens_a_screen_opens_it_at_once_and_shows_no_stacks() {
    let (mut app, player, cell) = at_a_lamp();
    // The lamp in each of its states, and nothing else.
    let blocks = app.world().resource::<Blocks>();
    let lamp = blocks.type_of("mossholm_survival:amber_lamp");
    let states: BTreeSet<BlockId> = (blocks.ids())
        .filter(|&id| blocks.block_type(id) == lamp)
        .collect();
    let opening = &app.world().main_state::<EditHolds>().unwrap().opening;
    assert_eq!(*opening, states);
    assert!(!opening.is_empty());
    used(&mut app, player, cell);
    assert_eq!(
        shown(&app, player),
        app.world().resource::<PackScreens>().inventory
    );
    assert_eq!(open(&app, player), None);
    assert!(
        app.world()
            .main_state::<Containers>()
            .unwrap()
            .get(cell)
            .is_none()
    );
}

#[test]
fn the_screen_of_a_block_closes_out_of_reach_and_with_it() {
    let (mut app, player, cell) = at_a_lamp();
    used(&mut app, player, cell);
    assert!(shown(&app, player).is_some());
    *app.world_mut().get_mut::<SimPos>(player).unwrap() = feet(20);
    app.update();
    assert_eq!(shown(&app, player), None);
    // Used from too far, it does not stay open.
    used(&mut app, player, cell);
    assert_eq!(shown(&app, player), None);

    *app.world_mut().get_mut::<SimPos>(player).unwrap() = feet(0);
    used(&mut app, player, cell);
    assert!(shown(&app, player).is_some());
    let mut world = app.world_mut().main_state_mut::<RealmBlocks>().unwrap();
    world.set_block(cell, BlockId::AIR);
    app.update();
    assert_eq!(shown(&app, player), None);
}

/// A chest stands in a realm that opens once the content is there, and nothing in that cell of the main one: who is
/// there opens it and fills it, and no longer has it open once it is back.
#[test]
fn a_chest_is_opened_in_the_realm_of_its_player() {
    let (mut app, player, chest, cell) = app();
    let realm = open_realm(app.world_mut(), RealmId::new(3).unwrap());
    let blocks = app.take_main::<RealmBlocks>();
    let mut bare = VoxelWorld::default();
    bare.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::Uniform(BlockId::AIR));
    app.insert_main(RealmBlocks(bare));
    let world = app.world_mut();
    world.entity_mut(realm).insert(blocks);
    let there = InRealm(RealmId::new(3).unwrap());
    world.entity_mut(player).insert(there);
    app.update();
    let mut holds = app.world_mut().get_mut::<EditHolds>(realm).unwrap();
    // Told the blocks that hold stacks as it opened.
    assert!(!holds.may_break(chest, cell));
    holds.used.push((player, cell));
    app.update();
    let (session, at) = open(&app, player).expect("opened");
    assert_eq!(at, cell);

    let inventory = app.world().get::<Inventory>(player).unwrap();
    let held = inventory.get(0).unwrap();
    let at = |container| SlotRef { container, slot: 0 };
    let action = SlotAction::Move {
        from: Seen {
            at: at(Container::Player),
            item: held.item,
            count: held.quantity,
            revision: inventory.revision(),
        },
        to: at(Container::Screen { session }),
        count: held.quantity,
    };
    let mut requests = app.world_mut().get_mut::<UiRequests>(player).unwrap();
    requests.push(UiRequest::Slot(action));
    app.update();
    let containers = app.world().get::<Containers>(realm).unwrap();
    assert_eq!(containers.get(cell).unwrap().iter().count(), 1);
    let main = app.world().main_state::<Containers>().unwrap();
    assert!(main.get(cell).is_none());

    let back = InRealm(RealmId::MAIN);
    app.world_mut().entity_mut(player).insert(back);
    app.update();
    assert_eq!(open(&app, player), None);
}
