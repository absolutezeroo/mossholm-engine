use std::num::NonZeroU16;
use std::sync::Arc;

use game_content::screens::{Screen, SlotHolder};
use game_content::test_support::{shipped, shipped_recipes};
use game_protocol::{FIRST_GRID_SLOT, FIRST_WORN_SLOT, ItemId, SlotAction, WireStack};
use game_sim::{Items, Recipes};
use game_voxel::ItemTypeId;

use super::super::slots::inventory_slot;
use super::super::view::SlotNode;
use super::*;

/// A screen of the shipped pack, without its look.
fn screen(id: &str) -> ScreenRoot {
    let screens = shipped().screens;
    let number = screens.number_of(id).unwrap();
    let (_, definition) = screens.get(number).unwrap();
    ScreenRoot {
        id: id.to_owned(),
        screen: Arc::new(Screen {
            definition: definition.clone(),
            look: None,
        }),
        scale: 1.0,
        source: String::new(),
    }
}

fn kind(name: &str) -> ItemTypeId {
    let id = shipped().items.id_of(&format!("mossholm_survival:{name}"));
    id.unwrap()
}

/// The places of the grid from its first, each what lies in it, `""` for nothing.
fn holding(places: &[(&str, u16)]) -> InventoryMirror {
    let stacks = (FIRST_GRID_SLOT..)
        .zip(places)
        .filter(|(_, (name, _))| !name.is_empty());
    InventoryMirror::with(
        1,
        stacks.map(|(slot, &(name, count))| {
            let stack = WireStack {
                kind: kind(name),
                item: ItemId::new(u64::from(slot)).unwrap(),
                count: NonZeroU16::new(count).unwrap(),
                wear: 0,
                mark: 0,
            };
            (slot, stack)
        }),
    )
}

fn app(id: &str, mirror: InventoryMirror) -> App {
    let mut app = App::new();
    app.insert_resource(Items(shipped().items))
        .insert_resource(Recipes(shipped_recipes()))
        .insert_resource(mirror)
        .init_resource::<MadeNow>()
        .init_resource::<WantedIcons>()
        .add_systems(Update, follow);
    app.world_mut().spawn(screen(id));
    app.update();
    app
}

fn now(app: &App) -> Option<(ItemTypeId, u16)> {
    let made = app.world().resource::<MadeNow>().0;
    made.map(|made| (made.item, made.count))
}

#[test]
fn what_lies_in_the_grid_is_shown_as_what_it_makes() {
    let planks = ("birch_planks", 3);
    let two = holding(&[planks, ("", 1), planks]);
    let mut app = app("mossholm_survival:inventory", two);
    assert_eq!(now(&app), Some((kind("stick"), 4)));
    // Its picture is asked for, held or not.
    let wanted = app.world().resource::<WantedIcons>();
    assert!(wanted.iter().eq([kind("stick")]));

    app.insert_resource(holding(&[planks, ("", 1), ("glass_bottle", 1)]));
    app.update();
    assert_eq!(now(&app), None);
    app.insert_resource(holding(&[planks, planks, planks, planks]));
    app.update();
    assert_eq!(now(&app), Some((kind("workbench"), 1)));
    // Nothing is made with no grid open.
    let mut screens = app.world_mut().query_filtered::<Entity, With<ScreenRoot>>();
    let open = screens.single(app.world()).unwrap();
    app.world_mut().despawn(open);
    app.update();
    assert_eq!(now(&app), None);
}

#[test]
fn a_larger_recipe_is_made_in_the_larger_grid_alone() {
    let (planks, stick, none) = (("oak_planks", 1), ("stick", 1), ("", 1));
    let pick = [planks, planks, planks, none, stick, none, none, stick, none];
    let app = app("mossholm_survival:workbench", holding(&pick));
    assert_eq!(now(&app), Some((kind("wooden_pickaxe"), 1)));
}

/// What is shown is as worn as what the server will make.
#[test]
fn a_worn_tool_is_shown_mended() {
    let pick = kind("wooden_pickaxe");
    let uses = shipped().items.get(pick).unwrap().uses().unwrap();
    let laid = |wear| {
        let whole = holding(&[("wooden_pickaxe", 1), ("oak_planks", 2)]);
        let stacks = whole.iter().map(|(slot, stack)| {
            let mut stack = *stack;
            if stack.kind == pick {
                stack.wear = wear;
            }
            (slot, stack)
        });
        InventoryMirror::with(1, stacks.collect::<Vec<_>>())
    };
    let mut app = app("mossholm_survival:inventory", laid(uses));
    let made = app.world().resource::<MadeNow>().0.unwrap();
    assert_eq!((made.item, made.count, made.times), (pick, 1, 1));
    assert_eq!(made.wear, uses - uses.div_ceil(4));
    // One that has all its uses is not mended.
    app.insert_resource(laid(0));
    app.update();
    assert_eq!(now(&app), None);
}

#[test]
fn a_grids_slots_are_the_players_past_its_inventory() {
    let screen = screen("mossholm_survival:workbench");
    let groups = &screen.screen.definition.slots;
    assert!(groups.iter().any(|group| group.from == SlotHolder::Grid));
    let mirror = InventoryMirror::default();
    let at = |group: &str, index| {
        let node = SlotNode {
            group: group.to_owned(),
            index,
        };
        inventory_slot(&screen, &node, &mirror)
    };
    let slot = |slot| {
        let container = Container::Player;
        Some(SlotRef { container, slot })
    };
    assert_eq!(at("storage", 2), slot(11));
    assert_eq!(at("grid", 0), slot(FIRST_GRID_SLOT));
    assert_eq!(at("grid", 8), slot(FIRST_GRID_SLOT + 8));
}

/// Each by the number the content gave it, whatever their order on the screen.
#[test]
fn the_slots_of_what_is_worn_are_numbered_one_by_one() {
    let mut root = screen("mossholm_survival:workbench");
    let mut definition = root.screen.definition.clone();
    let mut group = definition.slots.first().unwrap().clone();
    group.name = "worn".to_owned();
    group.from = SlotHolder::Worn;
    (group.count, group.worn) = (2, vec![5, 1]);
    definition.slots.insert(0, group);
    root.screen = Arc::new(Screen {
        definition,
        look: None,
    });
    let mirror = InventoryMirror::default();
    let at = |index| {
        let node = SlotNode {
            group: "worn".to_owned(),
            index,
        };
        inventory_slot(&root, &node, &mirror).map(|at| at.slot)
    };
    assert_eq!(at(0), Some(FIRST_WORN_SLOT + 5));
    assert_eq!(at(1), Some(FIRST_WORN_SLOT + 1));
    assert_eq!(at(2), None);
}

/// Pressed on what is made and let go over a slot: put there. Let go anywhere else: nothing.
#[test]
fn what_is_made_is_dragged_to_a_slot() {
    let planks = ("oak_planks", 1);
    let two = holding(&[planks, ("", 1), planks]);
    let mut app = app("mossholm_survival:inventory", two);
    app.init_resource::<Taken>()
        .init_resource::<Picked>()
        .insert_resource(ButtonInput::<MouseButton>::default())
        .add_message::<ScreenRequest>()
        .add_systems(Update, drag.after(follow));
    let made = app.world_mut().spawn((MadeNode, Hovered(true))).id();
    let node = SlotNode {
        group: "storage".to_owned(),
        index: 0,
    };
    let slot = app.world_mut().spawn((node, Hovered(false))).id();
    let mut dragged = |over_slot: bool| {
        let world = app.world_mut();
        world.entity_mut(made).insert(Hovered(true));
        world.entity_mut(slot).insert(Hovered(false));
        let mut buttons = world.resource_mut::<ButtonInput<MouseButton>>();
        buttons.clear();
        buttons.press(MouseButton::Left);
        app.update();
        let world = app.world_mut();
        world.entity_mut(made).insert(Hovered(false));
        world.entity_mut(slot).insert(Hovered(over_slot));
        let mut buttons = world.resource_mut::<ButtonInput<MouseButton>>();
        buttons.clear();
        buttons.release(MouseButton::Left);
        app.update();
        let mut requests = app.world_mut().resource_mut::<Messages<ScreenRequest>>();
        requests.drain().collect::<Vec<_>>()
    };
    assert_eq!(dragged(false), []);
    let asked = dragged(true);
    let to = SlotRef {
        container: Container::Player,
        slot: 9,
    };
    assert!(
        matches!(asked.as_slice(), [ScreenRequest::Slot(SlotAction::Craft { times: 1, to: Some(slot), .. })]
            if *slot == to),
        "{asked:?}"
    );
}

/// What is told is what there is to hold, not how often it was made; asked for as many as can be, that is all.
#[test]
fn an_answer_says_how_many_and_why_not_more() {
    let texts = Texts::default();
    let words = |times, stop| {
        let recipe = 0;
        Answer::words(
            RecipeMade {
                recipe,
                times,
                stop,
            },
            4,
            &texts,
        )
    };
    assert_eq!(words(3, None), "Made: 12");
    assert_eq!(words(3, Some(RecipeStop::Lacking)), "Made: 12");
    assert_eq!(
        words(3, Some(RecipeStop::NoRoom)),
        "Made: 12\nNo room for more"
    );
    assert_eq!(
        words(0, Some(RecipeStop::Lacking)),
        "Something it takes is missing"
    );
}
