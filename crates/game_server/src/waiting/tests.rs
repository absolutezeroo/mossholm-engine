//! What waits for a player is there once, whatever order the writer tells of it in; it is taken as far as there is room, and goes
//! once it waited too long.

use std::num::NonZeroU16;

use game_persistence::{EndingStep, ItemOp, PlayerSession, StoredStack};
use game_protocol::ItemId;
use game_sim::Items;

use super::*;
use crate::inventory::{InventoryLimits, ItemIds};
use crate::realm::InRealm;
use crate::world::ChunkSaves;

const STONE: &str = "mossholm_survival:stone";
const LATE: u64 = 500;

fn stack(item: u64, slot: u16, quantity: u16) -> StoredStack {
    StoredStack {
        item: ItemId::new(item).unwrap(),
        name: STONE.to_owned(),
        quantity: NonZeroU16::new(quantity).unwrap(),
        slot,
        wear: 0,
        data: None,
        inside: Vec::new(),
    }
}

fn left(stack: StoredStack, until: u64, given: bool) -> WaitingStack {
    WaitingStack {
        stack,
        realm: "ns:deep".to_owned(),
        until,
        given,
    }
}

#[derive(Resource, Default)]
struct Heard(Vec<String>);

/// A server with one player, who holds `held`, where nothing but this runs.
fn playing(held: Vec<StoredStack>) -> (App, Entity) {
    let mut app = App::new();
    app.init_resource::<WaitingReads>()
        .init_resource::<ChunkSaves>()
        .init_resource::<ItemIds>()
        .init_resource::<Heard>()
        .insert_resource(Items(game_content::test_support::shipped().items.clone()))
        .insert_resource(InventoryLimits {
            slots: 2,
            ..InventoryLimits::default()
        })
        .insert_resource(WorldClock::at(LATE))
        .insert_resource(Tick(EVERY))
        .add_observer(read_for_who_comes)
        .add_observer(
            |added: On<'_, '_, WaitingAdded>, mut heard: ResMut<'_, Heard>| {
                heard.0.push(added.realm.to_string());
            },
        )
        .add_observer(
            |gone: On<'_, '_, WaitingExpired>, mut heard: ResMut<'_, Heard>| {
                heard.0.push(format!("{} {}", gone.count, gone.item));
            },
        )
        .add_observer(
            |taken: On<'_, '_, WaitingTaken>, mut heard: ResMut<'_, Heard>| {
                heard
                    .0
                    .push(format!("{} {} taken", taken.count, taken.item));
            },
        )
        .add_systems(Update, (arrive, expire, give_back, tell_taken).chain());
    let whose = SessionPlayer {
        player: PlayerId::FIRST,
        session: PlayerSession::FIRST,
    };
    let held = Inventory::from_stored(held);
    let player = (whose, InRealm::default(), held, KeptMode::default());
    let player = app.world_mut().spawn(player).id();
    (app, player)
}

fn told(app: &mut App, told: Vec<Told>) {
    app.world_mut()
        .resource_mut::<WaitingReads>()
        .told
        .extend(told);
    app.update();
}

/// The slot and the number of what waits for `player`, and of what they hold.
fn has(app: &App, player: Entity) -> (Vec<(u16, u16)>, Vec<(u16, u16)>) {
    let world = app.world();
    let waits = world.get::<Waiting>(player).unwrap().iter();
    let held = world.get::<Inventory>(player).unwrap().iter();
    (
        waits
            .map(|(slot, held, _)| (slot, held.quantity.get()))
            .collect(),
        held.map(|(slot, held)| (slot, held.quantity.get()))
            .collect(),
    )
}

/// What is put aside before all was read is among it; after, it is added; and nothing waits for who was not read.
#[test]
fn each_stack_waits_once() {
    let (mut app, player) = playing(Vec::new());
    let first = PlayerId::FIRST;
    let one = left(stack(1, 0, 5), LATE + 1, false);
    let two = left(stack(2, 1, 6), LATE + 1, false);
    told(&mut app, vec![Told::More(first, one.clone())]);
    assert_eq!(has(&app, player).0, []);
    assert!(
        app.world()
            .resource::<WaitingReads>()
            .wanted
            .contains(&first)
    );
    told(
        &mut app,
        vec![Told::All(first, vec![one]), Told::More(first, two)],
    );
    assert_eq!(has(&app, player).0, [(0, 5), (1, 6)]);
    assert_eq!(app.world().resource::<Heard>().0, ["ns:deep"; 1]);
    let stranger = PlayerId::new(9).unwrap();
    told(
        &mut app,
        vec![Told::More(stranger, left(stack(3, 0, 1), 0, true))],
    );
    assert_eq!(has(&app, player).0.len(), 2);
}

/// The answer to one who left and came back is not taken for that to the second time.
#[test]
fn only_the_last_answer_counts() {
    let player = PlayerId::FIRST;
    let mut reads = WaitingReads::default();
    reads.asked.insert(player, RequestId(4));
    let answer = |id, stacks| Reply {
        id: RequestId(id),
        result: Ok(Outcome::Waiting { player, stacks }),
    };
    assert!(reads.on_reply(&answer(3, vec![left(stack(1, 0, 5), 0, false)])));
    assert_eq!(reads.told.len(), 0);
    let step = EndingStep {
        waits: vec![(player, left(stack(2, 1, 1), 0, false))],
        ..EndingStep::default()
    };
    let ending = Reply {
        id: RequestId(5),
        result: Ok(Outcome::RealmEnding(step)),
    };
    assert!(!reads.on_reply(&ending), "it is for others too");
    assert!(reads.on_reply(&answer(4, Vec::new())));
    assert!(matches!(
        reads.told.make_contiguous(),
        [Told::More(..), Told::All(..)]
    ));
    assert!(reads.asked.is_empty());
}

/// As many as one stack holds of it.
fn full() -> u16 {
    let items = &game_content::test_support::shipped().items;
    let stone = items.id_of(STONE).unwrap();
    items.get(stone).unwrap().max_stack
}

/// It comes back by itself as far as there is room, the rest at another turn; what does not, and what a realm's own slots would keep, waits.
#[test]
fn what_comes_back_does_as_far_as_there_is_room() {
    let full = full();
    let (mut app, player) = playing(vec![stack(7, 0, full - 4), stack(8, 1, full)]);
    app.world_mut()
        .get_mut::<KeptMode>(player)
        .unwrap()
        .lent
        .set = Some("ns:set".to_owned());
    let all = vec![
        left(stack(1, 0, 10), LATE + 1, true),
        left(stack(2, 1, 3), LATE + 1, false),
    ];
    told(&mut app, vec![Told::All(PlayerId::FIRST, all)]);
    assert_eq!(has(&app, player).0, [(0, 10), (1, 3)]);
    app.world_mut()
        .get_mut::<KeptMode>(player)
        .unwrap()
        .lent
        .set = None;
    app.update();
    assert_eq!(
        has(&app, player),
        (vec![(0, 6), (1, 3)], vec![(0, full), (1, full)])
    );
    app.update();
    let ops = app.world().resource::<ChunkSaves>().pending_item_ops();
    assert_eq!(ops.len(), 1, "nothing is done without room");
    assert!(matches!(&ops[0], ItemOp::Merge { from, count, .. }
        if from.at.owner == game_persistence::ItemOwner::Waiting(PlayerId::FIRST) && count.get() == 4));
    let listed = |app: &mut App| {
        let mut waits = app.world_mut().get_mut::<Waiting>(player).unwrap();
        let listed = waits.listed();
        assert!(Arc::ptr_eq(&listed, &waits.listed()), "made once");
        let of = |one: &Listed| (one.slot, one.count, one.about.returns());
        listed.iter().map(of).collect::<Vec<_>>()
    };
    assert_eq!(listed(&mut app), [(0, 6, true), (1, 3, false)]);
    *app.world_mut().get_mut::<Inventory>(player).unwrap() = Inventory::default();
    app.update();
    assert_eq!(has(&app, player), (vec![(1, 3)], vec![(0, 6)]));
    assert_eq!(listed(&mut app), [(1, 3, false)]);
    let heard = &app.world().resource::<Heard>().0;
    let taken = ["4", "6"].map(|count| format!("{count} {STONE} taken"));
    assert_eq!(heard[1..], taken);
}

/// Nobody took it in time: it goes with what it holds, and is told.
#[test]
fn what_waited_too_long_goes() {
    let (mut app, player) = playing(Vec::new());
    let mut bag = stack(1, 0, 1);
    bag.inside = vec![stack(2, 0, 9)];
    let all = vec![left(bag, LATE, true), left(stack(3, 1, 3), LATE + 1, false)];
    told(&mut app, vec![Told::All(PlayerId::FIRST, all)]);
    assert_eq!(has(&app, player), (vec![(1, 3)], vec![]));
    let ops = app.world().resource::<ChunkSaves>().pending_item_ops();
    let gone: Vec<u64> = (ops.iter())
        .map(|op| match op {
            ItemOp::Destroy { from, .. } => from.item.get(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(gone, [2, 1], "what it holds first");
    let heard = &app.world().resource::<Heard>().0;
    assert_eq!(heard[1..], ["1 mossholm_survival:stone"]);
}
