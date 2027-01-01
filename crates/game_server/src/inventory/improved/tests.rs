//! What stacks carry: how it is kept, what it comes to, who may put it on what, and what is told of it.

use std::num::NonZeroU16;

use bevy::ecs::system::RunSystemOnce as _;
use game_content::test_support::shipped;
use game_persistence::{ItemOp, PlayerSession, StoredStack};
use game_protocol::{Improved, ItemId, PlayerId};

use super::super::sync::labels;
use super::super::{InventoryLimits, ItemIds, ItemSystem, NotBettered, WornItems, given_by};
use super::*;
use crate::gauges::GivenKinds;
use crate::gaze::SaidHand;
use crate::session::SessionPlayer;
use crate::world::ChunkSaves;

const PICK: &str = "mossholm_survival:wooden_pickaxe";
const SWORD: &str = "mossholm_survival:stone_sword";
const STICK: &str = "mossholm_survival:stick";

const KEEN: &str = "mossholm_survival:keen";
const BLUNT: &str = "mossholm_survival:blunt";
const TOUGH: &str = "mossholm_survival:tough";
/// `keen` and `blunt` are never on one; `tough` spares a half, then all it may.
const FILES: [(&str, &str); 3] = [
    (
        "blunt.ron",
        r#"(on: ["mossholm_survival:stone_sword"], group: "mossholm_survival:edge",
            changes: [amount_given(first: 50)])"#,
    ),
    (
        "keen.ron",
        r#"(on: ["mossholm_survival:stone_sword"], levels: 3, group: "mossholm_survival:edge",
            changes: [strike(first: 1, each: 0.5), throws_more(first: 1, each: 1, apart: 10)])"#,
    ),
    (
        "tough.ron",
        r#"(on: ["mossholm_survival:stone_sword", "mossholm_survival:wooden_pickaxe"], levels: 2,
            changes: [wear(first: 50, each: 45)])"#,
    ),
];

/// The items of `world`, the shipped ones without any, may be improved by these files of the game pack, whose statuses are
/// those of its bodies.
pub(crate) fn improving(world: &mut World, files: &[(&str, &str)]) {
    let mut loaded = shipped();
    if let Some(items) = world.get_resource::<Items>() {
        loaded.items = items.0.clone();
    }
    let loaded = game_content::test_support::improving(loaded, files);
    let bodies = world.get_resource_or_init::<BodyRules>();
    let improves = Improves::new(&loaded.rules.improvements, &bodies);
    world.insert_resource(improves);
    world.insert_resource(Items(loaded.items));
}

/// Puts one on what is in `slot` of `player`, as a command does.
pub(crate) fn improve(
    world: &mut World,
    player: Entity,
    slot: u16,
    asked: (&str, Option<u8>),
) -> Result<u8, NotBettered> {
    let (name, level) = (asked.0.to_owned(), asked.1);
    let improved = world.run_system_once(move |mut system: ItemSystem<'_, '_>| {
        system.improve_now(player, slot, (&name, level))
    });
    improved.unwrap()
}

/// A player with a sword, a pick and some sticks.
fn app() -> (App, Entity) {
    let mut app = App::new();
    improving(app.world_mut(), &FILES);
    app.insert_resource(ItemIds::default())
        .init_resource::<InventoryLimits>()
        .init_resource::<ChunkSaves>();
    let stack = |slot: u16, name: &str, quantity: u16| StoredStack {
        item: ItemId::new(u64::from(slot) + 1).unwrap(),
        name: name.to_owned(),
        quantity: NonZeroU16::new(quantity).unwrap(),
        slot,
        wear: 0,
        data: None,
        inside: Vec::new(),
    };
    let session = SessionPlayer {
        player: PlayerId::new(1).unwrap(),
        session: PlayerSession::FIRST,
    };
    let stacks = vec![stack(0, SWORD, 1), stack(1, PICK, 1), stack(2, STICK, 9)];
    let player = app
        .world_mut()
        .spawn((session, Inventory::from_stored(stacks), SelectedSlot(0)))
        .id();
    (app, player)
}

fn carries(app: &App, player: Entity, slot: u16) -> Vec<(String, u8)> {
    let inventory = app.world().get::<Inventory>(player).unwrap();
    let all = kept(inventory.get(slot).unwrap().data.as_ref());
    all.into_iter()
        .map(|(name, level)| (name.to_owned(), level))
        .collect()
}

/// What the stack in `slot` comes to.
fn betters(app: &App, player: Entity, slot: u16) -> Betters {
    let world = app.world();
    let inventory = world.get::<Inventory>(player).unwrap();
    let improves = world.resource::<Improves>();
    improves.of(inventory.get(slot).unwrap(), world.resource::<Items>())
}

fn ops(app: &App) -> Vec<ItemOp> {
    app.world().resource::<ChunkSaves>().pending_item_ops()
}

/// Names and levels as they are kept, `data` being what else the stack has.
fn carrying(data: Option<&StackData>, all: &[(&str, u8)]) -> StackData {
    written(data, &all.iter().copied().collect()).unwrap()
}

#[test]
fn one_is_kept_by_its_name_beside_what_mods_keep() {
    let mods = StackData::with(None, "m", Some(&b"1"[..])).unwrap();
    let data = carrying(Some(&mods), &[("m:b", 2), ("m:a", 1)]);
    assert_eq!(kept(Some(&data)), [("m:a", 1), ("m:b", 2)]);
    assert_eq!(data.compartment("m"), Some(&b"1"[..]));
    // The same whatever the order they came in, so that two stacks that carry the same are one.
    assert_eq!(data, carrying(Some(&mods), &[("m:a", 1), ("m:b", 2)]));

    let less = without(Some(&data), "m:a").unwrap().unwrap();
    assert_eq!(kept(Some(&less)), [("m:b", 2)]);
    assert_eq!(without(Some(&less), "m:a"), None);
    assert_eq!(without(Some(&less), "m:b"), Some(Some(mods)));
    let alone = carrying(None, &[("m:a", 1)]);
    assert_eq!(without(Some(&alone), "m:a"), Some(None), "a plain stack");
    assert_eq!(kept(None), []);
}

/// Bytes cut short or made up: what can be read is, and nothing fails.
#[test]
fn a_damaged_compartment_is_read_as_far_as_it_goes() {
    let of = |bytes: &[u8]| StackData::with(None, ENGINE_PACK_ID, Some(bytes)).unwrap();
    for (bytes, expected) in [
        (&[][..], &[][..]),
        (&[3, b'm'], &[]),
        (&[1, b'm'], &[]),
        (&[1, b'm', 2, 9], &[("m", 2)]),
        (&[1, 0xff, 2, 1, b'm', 3], &[("m", 3)]),
    ] {
        assert_eq!(kept(Some(&of(bytes))), expected, "{bytes:?}");
    }
    let many: Vec<u8> = (0..100).flat_map(|name| [1, name, 1]).collect();
    assert_eq!(kept(Some(&of(&many))).len(), MAX_ON_A_STACK);
}

#[test]
fn what_a_stack_carries_adds_up_by_its_levels() {
    let (mut app, player) = app();
    assert_eq!(betters(&app, player, 0), Betters::default());
    assert_eq!(improve(app.world_mut(), player, 0, (KEEN, None)), Ok(1));
    assert_eq!(improve(app.world_mut(), player, 0, (KEEN, None)), Ok(2));
    assert_eq!(improve(app.world_mut(), player, 0, (TOUGH, Some(2))), Ok(2));
    let sword = betters(&app, player, 0);
    assert_eq!((sword.strike, sword.thrown), (1_500, (2, 10_000)));
    assert_eq!(sword.spared, MOST_SPARED * 1_000);
    assert_eq!(sword.given, 0);

    // A level past the highest counts as the highest; what no pack has, or what is not for it, as nothing.
    let inventory = app.world().get::<Inventory>(player).unwrap();
    let data = carrying(None, &[(KEEN, 200), ("gone:one", 1), ("m:x", 3)]);
    let mut sword = inventory.get(0).unwrap().clone();
    sword.data = Some(data.clone());
    let mut pick = inventory.get(1).unwrap().clone();
    pick.data = Some(data);
    let (items, improves) = (
        app.world().resource::<Items>(),
        app.world().resource::<Improves>(),
    );
    assert_eq!(improves.of(&sword, items).strike, 2_000);
    assert_eq!(improves.of(&pick, items), Betters::default());
    // Worn out, it has none of it.
    sword.wear = u16::MAX;
    assert_eq!(improves.of(&sword, items), Betters::default());
}

#[test]
fn one_is_put_on_what_it_is_for_and_taken_away() {
    let (mut app, player) = app();
    assert_eq!(improve(app.world_mut(), player, 0, (KEEN, Some(2))), Ok(2));
    assert_eq!(carries(&app, player, 0), [(KEEN.to_owned(), 2)]);
    let inventory = app.world().get::<Inventory>(player).unwrap();
    assert_eq!(inventory.get(0).unwrap().item, ItemId::new(1).unwrap());
    assert!(matches!(ops(&app)[..], [ItemOp::SetData { .. }]));

    let not = |why| Err(NotBettered::Not(why));
    for (slot, asked, refused) in [
        (0, (KEEN, Some(2)), not(NotImproved::AlreadyThere)),
        (0, (KEEN, Some(1)), not(NotImproved::AlreadyThere)),
        (0, (KEEN, Some(4)), not(NotImproved::NoSuchLevel)),
        (0, (BLUNT, None), not(NotImproved::Excluded)),
        (0, ("gone:one", None), not(NotImproved::Unknown)),
        (0, (TOUGH, Some(0)), Err(NotBettered::HasNot)),
        (1, (KEEN, None), not(NotImproved::NotForIt)),
        (7, (KEEN, None), Err(NotBettered::Nothing)),
    ] {
        assert_eq!(
            improve(app.world_mut(), player, slot, asked),
            refused,
            "{asked:?}"
        );
    }
    assert_eq!(ops(&app).len(), 1, "what is refused records nothing");
    assert_eq!(carries(&app, player, 0), [(KEEN.to_owned(), 2)]);

    assert_eq!(improve(app.world_mut(), player, 0, (KEEN, Some(0))), Ok(0));
    assert_eq!(carries(&app, player, 0), []);
    let inventory = app.world().get::<Inventory>(player).unwrap();
    assert_eq!(inventory.get(0).unwrap().data, None, "plain again");
    assert_eq!(improve(app.world_mut(), player, 0, (BLUNT, None)), Ok(1));
}

#[test]
fn what_would_not_fit_or_could_not_be_saved_is_refused() {
    let (mut app, player) = app();
    app.insert_resource(InventoryLimits {
        data_bytes: 8,
        ..InventoryLimits::default()
    });
    let too_large = improve(app.world_mut(), player, 0, (KEEN, None));
    assert_eq!(too_large, Err(NotBettered::TooLarge));
    app.init_resource::<InventoryLimits>();
    app.world_mut().resource_mut::<ChunkSaves>().halt("a test");
    let not_saving = improve(app.world_mut(), player, 0, (KEEN, None));
    assert_eq!(not_saving, Err(NotBettered::NotSaving));
    assert_eq!(carries(&app, player, 0), []);
}

/// What is spared is the chance that a use is taken, whatever the draw: none is lost below it, and every one above.
/// An improvement put on by a command is heard by the scripts, with the level it comes from; and one taken away.
#[test]
fn what_is_improved_is_noted_for_the_scripts() {
    use crate::inventory::{Better, ItemsBettered};

    let (mut app, player) = app();
    app.init_resource::<ItemsBettered>();
    for level in [None, None, Some(0)] {
        improve(app.world_mut(), player, 0, (KEEN, level)).unwrap();
    }
    let heard = app
        .world_mut()
        .run_system_once(|mut system: ItemSystem<'_, '_>| system.take_bettered())
        .unwrap();
    let levels: Vec<(u8, u8)> = (heard.into_iter())
        .filter_map(|one| match one.how {
            Better::Improved { was, level, .. } => Some((was, level)),
            Better::Mended { .. } => None,
        })
        .collect();
    assert_eq!(levels, [(0, 1), (1, 2), (2, 0)]);
}

#[test]
fn uses_are_spared_by_chance() {
    let half = Betters {
        spared: WHOLE / 2,
        ..Betters::default()
    };
    assert_eq!(half.worn_by(1, 0), 1);
    assert_eq!(half.worn_by(1, WHOLE / 2 - 1), 1);
    assert_eq!(half.worn_by(1, WHOLE / 2), 0);
    assert_eq!((half.worn_by(3, 0), half.worn_by(3, WHOLE - 1)), (2, 1));
    let most = Betters {
        spared: MOST_SPARED * 1_000,
        ..Betters::default()
    };
    let taken = (0..WHOLE).filter(|&drawn| most.worn_by(1, drawn) == 1);
    assert_eq!(taken.count(), 5_000);
    let none = Betters::default();
    assert_eq!((none.worn_by(7, 0), none.worn_by(7, WHOLE - 1)), (7, 7));
}

#[test]
fn what_is_held_gives_what_it_carries_once_a_level() {
    let (mut app, player) = app();
    app.insert_resource(Improves(vec![Vec::new(), vec![Does::Gives(4)], Vec::new()]));
    improve(app.world_mut(), player, 0, (KEEN, Some(3))).unwrap();
    let world = app.world();
    let (inventory, items) = (
        world.get::<Inventory>(player).unwrap(),
        world.resource::<Items>(),
    );
    let gives = |slot| {
        let (kinds, worn): (_, Option<&WornItems>) = (GivenKinds::default(), None);
        let held = (inventory, Some(SelectedSlot(slot)));
        let improves = world.resource::<Improves>();
        given_by(held, items, (&kinds, worn, Some(improves)))
    };
    assert_eq!(gives(0), crate::gauges::ItemsGive::of([4, 4, 4]));
    assert_eq!(gives(1), crate::gauges::ItemsGive::default());
}

/// Its holder is told all of it, those of packs that are gone as such; the others that it is improved, and no more.
#[test]
fn what_a_stack_carries_is_told() {
    let (mut app, player) = app();
    app.add_systems(Update, show_improved);
    app.world_mut()
        .entity_mut(player)
        .insert(SaidHand::default());
    let shown = |app: &mut App| {
        app.update();
        app.world().get::<ImprovedHand>(player).unwrap().0
    };
    assert_eq!(shown(&mut app), None);
    improve(app.world_mut(), player, 0, (KEEN, Some(2))).unwrap();
    let items = app.world().resource::<Items>().0.clone();
    assert_eq!(shown(&mut app), items.id_of(SWORD));

    let mut told = labels(app.world().get::<Inventory>(player).unwrap(), &items);
    let (_, label) = told.pop_first().unwrap();
    let keen = Improved {
        number: items.improvements().number(KEEN),
        level: 2,
    };
    assert_eq!(label.improved.as_slice(), [keen]);
    assert!(told.is_empty() && label.lines.as_slice().is_empty());

    // Another slot, then one that only what is gone improves.
    app.world_mut().entity_mut(player).insert(SelectedSlot(1));
    assert_eq!(shown(&mut app), None);
    let gone = carrying(None, &[("gone:one", 3)]);
    let stack = StoredStack {
        item: ItemId::new(1).unwrap(),
        name: PICK.to_owned(),
        quantity: NonZeroU16::MIN,
        slot: 1,
        wear: 0,
        data: Some(gone.bytes().into()),
        inside: Vec::new(),
    };
    *app.world_mut().get_mut::<Inventory>(player).unwrap() = Inventory::from_stored(vec![stack]);
    assert_eq!(shown(&mut app), None);
    let told = labels(app.world().get::<Inventory>(player).unwrap(), &items);
    let gone = Improved {
        number: None,
        level: 3,
    };
    assert!(
        told.values()
            .all(|label| label.improved.as_slice() == [gone])
    );
    assert_eq!(told.len(), 1);
}
