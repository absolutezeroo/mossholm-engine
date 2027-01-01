//! The keyboard on a screen laid out by Bevy, pressed key by key.

use std::num::NonZeroU16;
use std::sync::Arc;

use bevy::ecs::system::RunSystemOnce;
use game_content::pack::parse_manifest;
use game_content::screens::{ScreenPack, load_screens};
use game_protocol::{ItemId, SlotAction, WireStack};
use game_voxel::ItemTypeId;

use super::super::ScreenAction;
use super::super::pick::{Dragged, Picked, click_slot};
use super::super::view::{SlotNode, open, sync};
use super::*;
use crate::net::inventory::{InventoryMirror, ScreenRequest};
use crate::texts::Texts;
use crate::ui::test_support::{add_layout, add_widgets, focused, tap};

/// Two rows of three slots, a slot alone, a button, and a slot that is not there.
const LOOK: &str = r#"(root: (kind: Panel, layout: (direction: Column, gap: 4), children: [
    (kind: SlotGrid(group: "own", columns: 3)),
    (kind: Slot(group: "spare", index: 0)),
    (name: "go", kind: Button(on_click: [Action("go")]), layout: (width: Px(60), height: Px(12))),
    (name: "gone", kind: Panel, visible: false, children: [(kind: Slot(group: "spare", index: 1))]),
]))"#;

const DEFINITION: &str =
    r#"(slots: [(name: "own", count: 6), (name: "spare", count: 2)], actions: ["go"])"#;

/// The screen open, with nine of a thing in its first slot.
fn app() -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    add_widgets(&mut app);
    add_layout(&mut app, UVec2::new(1280, 720));
    let stack = WireStack {
        kind: ItemTypeId(0),
        item: ItemId::new(1).unwrap(),
        count: NonZeroU16::new(9).unwrap(),
        wear: 0,
        mark: 0,
    };
    app.insert_resource(InventoryMirror::with(7, [(0, stack)]))
        .init_resource::<Picked>()
        .init_resource::<Dragged>()
        .init_resource::<Keys>()
        .init_resource::<Texts>()
        .add_message::<ScreenAction>()
        .add_message::<ScreenRequest>()
        .add_observer(roam)
        .add_observer(press)
        .add_observer(stop_here)
        .add_observer(click_slot)
        .add_systems(Update, (sync, keep_stops).chain());
    let manifest = parse_manifest(r#"(id: "ns", version: "0.1.0", api_version: 1, depends: [])"#);
    let mut screens = load_screens(&[ScreenPack {
        dir: "dir",
        manifest: &manifest.unwrap(),
        definitions: &[("bag.ron", DEFINITION)],
        looks: &[("bag.ron", LOOK)],
        textures: &[],
    }])
    .unwrap();
    let screen = Arc::new(screens.remove("ns:bag").unwrap());
    let mut commands = app.world_mut().commands();
    open(&mut commands, "ns:bag".to_owned(), screen, Vec::new());
    app.world_mut().flush();
    app.update();
    app.update();
    app
}

/// What has the keyboard: a slot by its group and place, or the button.
fn on(app: &App) -> String {
    let Some(focused) = focused(app) else {
        return String::new();
    };
    let world = app.world();
    if let Some(slot) = world.get::<SlotNode>(focused) {
        return format!("{}{}", slot.group, slot.index);
    }
    let button = world.get::<UiButton>(focused);
    button.map_or_else(String::new, |_| "go".to_owned())
}

fn walk(app: &mut App, keys: &[(KeyCode, &str)]) {
    for (step, (key, expected)) in keys.iter().enumerate() {
        tap(app, *key);
        assert_eq!(on(app), *expected, "step {step}, {key:?}");
    }
}

fn asked(app: &mut App) -> Vec<SlotAction> {
    let mut requests = app.world_mut().resource_mut::<Messages<ScreenRequest>>();
    let actions = requests.drain().filter_map(|request| match request {
        ScreenRequest::Slot(action) => Some(action),
        _ => None,
    });
    actions.collect()
}

#[test]
fn the_arrows_go_to_what_is_nearest_that_way() {
    use KeyCode::{ArrowDown as Down, ArrowLeft as Left, ArrowRight as Right, ArrowUp as Up};
    let mut app = app();
    walk(
        &mut app,
        &[
            // From nothing, the first.
            (Down, "own0"),
            (Up, "own0"),
            (Left, "own0"),
            (Right, "own1"),
            (Right, "own2"),
            (Right, "own2"),
            (Down, "own5"),
            // Through what stands alone in its row, and back in the same column.
            (Down, "spare0"),
            (Down, "go"),
            (Down, "go"),
            (Up, "spare0"),
            (Up, "own5"),
            (Left, "own4"),
            (Up, "own1"),
        ],
    );
}

/// The slots of the grid are one stop, the last the keyboard was on; what is not there is none.
#[test]
fn tab_stops_once_in_rows_of_slots() {
    use KeyCode::{ArrowRight as Right, Tab};
    let mut app = app();
    walk(
        &mut app,
        &[
            (Tab, "own0"),
            (Right, "own1"),
            (Tab, "spare0"),
            (Tab, "go"),
            (Tab, "own1"),
        ],
    );
}

#[test]
fn a_key_on_a_slot_is_a_click_on_it() {
    let mut app = app();
    let picked = |app: &App| app.world().resource::<Picked>().is_some();
    // Nothing is in hand: nothing is thrown.
    walk(
        &mut app,
        &[(KeyCode::ArrowDown, "own0"), (KeyCode::Delete, "own0")],
    );
    assert!(!picked(&app));
    tap(&mut app, KeyCode::Enter);
    assert!(picked(&app));
    assert_eq!(asked(&mut app), []);
    // One is put down, then one thrown.
    tap(&mut app, KeyCode::ArrowRight);
    tap(&mut app, KeyCode::Space);
    tap(&mut app, KeyCode::Delete);
    let done = asked(&mut app);
    let [
        SlotAction::Move { to, count, .. },
        SlotAction::Drop { count: thrown, .. },
    ] = done.as_slice()
    else {
        panic!("{done:?}");
    };
    assert_eq!((to.slot, count.get(), thrown.get()), (1, 1, 1));
}

/// The keys are under the mouse only for who asks between the two, and until it moves.
#[test]
fn the_keys_have_the_pointer_until_the_mouse_moves() {
    let mut app = app();
    tap(&mut app, KeyCode::ArrowDown);
    let slot = focused(&app).unwrap();
    let under = |app: &App| -> Vec<Entity> {
        let map = app.world().resource::<HoverMap>();
        let mouse = map.get(&PointerId::Mouse);
        mouse.map_or_else(Vec::new, |mouse| mouse.keys().copied().collect())
    };
    let before = under(&app);
    let world = app.world_mut();
    world.run_system_once(lend).unwrap();
    assert_eq!(under(&app), [slot]);
    app.world_mut().run_system_once(give_back).unwrap();
    assert_eq!(under(&app), before);

    // On something else than a slot, the one the mouse was left on is not pointed at either.
    let other = app.world_mut().spawn_empty().id();
    app.world_mut()
        .resource_mut::<HoverMap>()
        .insert(PointerId::Mouse, EntityHashMap::from_iter([(slot, hit())]));
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(other, FocusCause::Navigated);
    app.world_mut().run_system_once(lend).unwrap();
    assert!(under(&app).is_empty());
    app.world_mut().run_system_once(give_back).unwrap();
    assert_eq!(under(&app), [slot]);
    let before = under(&app);

    app.world_mut()
        .resource_mut::<AccumulatedMouseMotion>()
        .delta = Vec2::X;
    app.world_mut().run_system_once(lend).unwrap();
    assert_eq!(under(&app), before);
    assert!(!app.world().resource::<Keys>().pointing);
}

/// A thing further aside than ahead is not that way; the nearest wins, then the straightest.
#[test]
fn the_nearest_that_way_wins() {
    let mut world = World::new();
    let mut at = |x: f32, y: f32| {
        let rect = Rect::from_center_size(Vec2::new(x, y), Vec2::splat(10.0));
        (world.spawn_empty().id(), rect)
    };
    let from = at(0.0, 0.0).1;
    let (near, far, aside, up) = (at(4.0, 20.0), at(0.0, 40.0), at(90.0, 20.0), at(0.0, -20.0));
    let all = [near, far, aside, up];
    let go = |way, column| toward(way, from, column, all.into_iter());
    assert_eq!(go(Way::Down, None), Some(near.0));
    assert_eq!(go(Way::Up, None), Some(up.0));
    assert_eq!(go(Way::Right, None), Some(aside.0));
    assert_eq!(go(Way::Left, None), None);
    assert_eq!(go(Way::Down, Some(90.0)), Some(aside.0), "its column");
}
