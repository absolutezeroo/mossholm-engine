//! The keyboard through the menus, with real keys: back where it was in the menu before, held by a
//! question, on the next row when its own is gone. Then how the menus open, on a clock of the test's.

use std::sync::Arc;

use bevy::input_focus::InputFocus;
use bevy::text::EditableText;
use bevy::ui::UiTransform;
use bevy::ui_widgets::Activate;
use game_content::screens::{Curve, Element, ElementKind, Offset, Opening};

use super::*;
use crate::ClientPhase;
use crate::input::action::ActionList;
use crate::looks::Menus;
use crate::settings::{FieldValue, PackOptions, Save, SettingKey, change_setting, store_for_tests};
use crate::ui::appear::Appearing;
use crate::ui::button::UiButton;
use crate::ui::recall::Step;
use crate::ui::test_support::{add_widgets, focus_on, focused, named, tap};
use crate::ui::text_field::replace;

fn app() -> App {
    let (store, _) = store_for_tests(Vec::new());
    let mut app = App::new();
    app.insert_resource(ActionList::with_packs(&PackOptions::default().actions));
    app.add_plugins((MinimalPlugins, crate::app_state::plugin));
    add_widgets(&mut app);
    app.add_plugins((
        crate::session::plugin,
        super::plugin,
        crate::lan::plugin,
        crate::settings::plugin,
    ))
    .add_sub_state::<ClientPhase>()
    .init_resource::<crate::settings::ViewDistance>()
    .init_resource::<crate::shading::fog::FogSettings>()
    .init_resource::<crate::video::VideoSettings>()
    .init_resource::<crate::terrain::far::FarViewSettings>()
    .init_resource::<crate::input::KeyBindings>()
    .insert_resource(SoloAvailable)
    .insert_resource(store);
    app.update();
    app
}

/// Presses the button `name` with the keyboard, then lets the screens follow.
fn enter(app: &mut App, name: &str) {
    let entity = named(app, name);
    focus_on(app, entity);
    tap(app, KeyCode::Enter);
    app.update();
}

fn escape(app: &mut App) {
    tap(app, KeyCode::Escape);
    app.update();
}

/// The name of the focused button, when it is still there.
fn on(app: &App) -> String {
    focused(app)
        .and_then(|entity| app.world().get::<UiButton>(entity))
        .map(|button| button.name.clone())
        .unwrap_or_default()
}

fn screen(app: &App) -> MenuScreen {
    *app.world().resource::<State<MenuScreen>>().get()
}

fn show_worlds(app: &mut App, ids: &[&str]) {
    let worlds = ids.iter().map(|&id| WorldEntry {
        id: id.to_owned(),
        name: format!("World {id}"),
        last_played: None,
        status: if id == "locked" {
            WorldStatus::Locked
        } else {
            WorldStatus::Ready
        },
        packs: Vec::new(),
        mode: None,
        allow_cheats: false,
        cheats_used: false,
        preview: None,
    });
    let list = WorldList {
        worlds: worlds.collect(),
        loaded: true,
        ..WorldList::default()
    };
    *app.world_mut().resource_mut::<WorldList>() = list;
    app.update();
}

#[test]
fn a_menu_come_back_to_has_the_focus_on_what_opened_the_other() {
    let mut app = app();
    for name in ["options", "multiplayer", "solo"] {
        enter(&mut app, name);
        assert_ne!(screen(&app), MenuScreen::Main, "{name}");
        escape(&mut app);
        assert_eq!(screen(&app), MenuScreen::Main, "{name}");
        assert_eq!(on(&app), name);
    }
    // Two menus deep, each its own.
    enter(&mut app, "solo");
    enter(&mut app, "new-world");
    assert_eq!(screen(&app), MenuScreen::CreateWorld);
    escape(&mut app);
    assert_eq!(screen(&app), MenuScreen::Solo);
    assert_eq!(on(&app), "new-world");
    escape(&mut app);
    assert_eq!(on(&app), "solo");
}

/// A tool, or a click that gives no focus, opens a menu too.
#[test]
fn what_opened_a_menu_needs_no_focus() {
    let mut app = app();
    let entity = named(&mut app, "options");
    app.world_mut().trigger(Activate { entity });
    app.update();
    app.update();
    assert_eq!(screen(&app), MenuScreen::Options);
    escape(&mut app);
    assert_eq!(on(&app), "options");
}

#[test]
fn the_pause_opened_again_starts_anew() {
    let mut app = app();
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::InGame);
    app.world_mut().spawn(crate::player::control::LocalPlayer);
    app.update();
    escape(&mut app);
    assert_eq!(on(&app), "resume");
    enter(&mut app, "options");
    escape(&mut app);
    assert_eq!(on(&app), "options");
    // Into the game, and the pause once more: Enter resumes.
    escape(&mut app);
    escape(&mut app);
    assert_eq!(on(&app), "resume");
}

/// Enter pressed twice on Delete deletes nothing, Tab stays among the answers, and Escape goes back to the
/// row.
#[test]
fn a_question_holds_the_keyboard() {
    let mut app = app();
    enter(&mut app, "solo");
    show_worlds(&mut app, &["a", "b", "c"]);
    enter(&mut app, "delete:b");
    assert_eq!(on(&app), "cancel-delete");
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..5 {
        tap(&mut app, KeyCode::Tab);
        seen.insert(on(&app));
    }
    let seen: Vec<String> = seen.into_iter().collect();
    assert_eq!(seen, ["cancel-delete", "confirm-delete"]);

    // The list read again while it asks: the answer the player was on keeps the focus.
    let confirm = named(&mut app, "confirm-delete");
    focus_on(&mut app, confirm);
    show_worlds(&mut app, &["c", "a", "b"]);
    assert_eq!(on(&app), "confirm-delete");

    // A click beside the buttons, and one on a button behind.
    app.world_mut().resource_mut::<InputFocus>().clear();
    app.update();
    app.update();
    assert_eq!(on(&app), "cancel-delete");
    let behind = named(&mut app, "back");
    focus_on(&mut app, behind);
    app.update();
    assert_eq!(on(&app), "cancel-delete");

    escape(&mut app);
    assert_eq!(on(&app), "delete:b");
    // It holds nothing any more.
    let back = named(&mut app, "back");
    focus_on(&mut app, back);
    app.update();
    assert_eq!(on(&app), "back");
}

#[test]
fn the_row_after_a_deleted_one_takes_the_focus() {
    let mut app = app();
    enter(&mut app, "solo");
    show_worlds(&mut app, &["a", "b", "locked", "c"]);
    enter(&mut app, "delete:b");
    enter(&mut app, "confirm-delete");
    assert_eq!(on(&app), "delete:b", "until it is gone");
    // In another order, and past what cannot be deleted.
    show_worlds(&mut app, &["c", "locked", "a"]);
    assert_eq!(on(&app), "delete:c");
    show_worlds(&mut app, &["locked", "a"]);
    assert_eq!(on(&app), "delete:a");
    show_worlds(&mut app, &[]);
    let left = on(&app);
    assert!(["new-world", "back"].contains(&left.as_str()), "{left}");
}

/// The question over every screen: held as the others, then the focus is on the same widget as before.
#[test]
fn the_display_question_gives_the_focus_back() {
    let mut app = app();
    enter(&mut app, "options");
    let done = named(&mut app, "done");
    focus_on(&mut app, done);
    let exclusive = FieldValue::Text("exclusive".to_owned());
    let mode = SettingKey::new("video", "display_mode");
    change_setting(app.world_mut(), mode, Some(exclusive), Save::Now).unwrap();
    app.update();
    assert_eq!(on(&app), "revert-display");
    for _ in 0..3 {
        tap(&mut app, KeyCode::Tab);
        assert!(on(&app).ends_with("-display"), "{}", on(&app));
    }
    escape(&mut app);
    assert_eq!(focused(&app), Some(done));
    assert_eq!(screen(&app), MenuScreen::Options);
}

/// Ten milliseconds a frame, and every menu opens in 300 from 20 pixels below, under a veil.
fn opening_app() -> App {
    let mut app = app();
    let step = std::time::Duration::from_millis(10);
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(step));
    let mut menus = app.world_mut().resource_mut::<Menus>();
    for (index, menu) in menus.0.values_mut().enumerate() {
        let look = Arc::make_mut(&mut menu.look);
        look.appears = Some(Opening {
            ms: 300,
            veil: Some("000000".to_owned()),
            from: Some(Offset { x: 0, y: 20 }),
            curve: Curve::Linear,
        });
        // No two have the same behind them.
        look.backdrop = Some(format!("0000{index:02x}"));
    }
    app
}

/// The menus that are opening, each with what is left of its veil.
fn opening(app: &mut App) -> Vec<f32> {
    let world = app.world_mut();
    let roots: Vec<Entity> = world
        .query_filtered::<Entity, With<Appearing>>()
        .iter(world)
        .collect();
    let veil = |root: Entity| {
        let last = *world.get::<Children>(root)?.last()?;
        let is_veil = world.get::<ZIndex>(last) == Some(&ZIndex(i32::MAX));
        is_veil.then(|| world.get::<BackgroundColor>(last).unwrap().0.alpha())
    };
    let left = |root| veil(root).unwrap_or_default();
    roots.into_iter().map(left).collect()
}

fn steps(app: &mut App) -> usize {
    let world = app.world_mut();
    world.query::<&Step>().iter(world).count()
}

fn wait(app: &mut App, frames: usize) {
    for _ in 0..frames {
        app.update();
    }
}

#[test]
fn a_menu_is_used_from_its_first_frame() {
    let mut app = opening_app();
    enter(&mut app, "options");
    let left = opening(&mut app);
    assert!(left.len() == 1 && left[0] > 0.5, "{left:?}");
    // Escape does not wait, and the title comes in its turn with the focus where it goes.
    escape(&mut app);
    assert_eq!(screen(&app), MenuScreen::Main);
    assert_eq!(on(&app), "options");
    assert_eq!((opening(&mut app).len(), steps(&mut app)), (1, 1));
    wait(&mut app, 35);
    assert!(opening(&mut app).is_empty());
    let button = named(&mut app, "options");
    let place = app.world().get::<UiTransform>(button).unwrap();
    assert_eq!(*place, UiTransform::IDENTITY);
}

#[test]
fn quick_ways_back_and_forth_leave_one_menu() {
    let mut app = opening_app();
    for _ in 0..10 {
        enter(&mut app, "solo");
        assert_eq!((opening(&mut app).len(), steps(&mut app)), (1, 1));
        escape(&mut app);
        assert_eq!((opening(&mut app).len(), steps(&mut app)), (1, 1));
    }
    wait(&mut app, 35);
    assert!(opening(&mut app).is_empty());
    let world = app.world_mut();
    let mut layers = world.query::<&ZIndex>();
    let veils = layers.iter(world).filter(|z| z.0 == i32::MAX);
    assert_eq!(veils.count(), 0);
}

/// The veil and the place are apart; between two menus with the same behind them there is no veil at all.
#[test]
fn a_background_two_menus_share_is_never_hidden() {
    let mut app = opening_app();
    enter(&mut app, "options");
    assert!(opening(&mut app)[0] > 0.0);
    escape(&mut app);
    let mut menus = app.world_mut().resource_mut::<Menus>();
    for menu in menus.0.values_mut() {
        Arc::make_mut(&mut menu.look).backdrop = Some("112233".to_owned());
    }
    enter(&mut app, "multiplayer");
    assert_eq!(opening(&mut app), [0.0], "it still comes from below");
}

#[test]
fn a_list_or_a_page_filled_again_opens_nothing() {
    let mut app = opening_app();
    enter(&mut app, "solo");
    wait(&mut app, 35);
    show_worlds(&mut app, &["a", "b"]);
    assert!(opening(&mut app).is_empty());
    escape(&mut app);
    enter(&mut app, "options");
    wait(&mut app, 35);
    enter(&mut app, "tab:controls");
    assert_eq!(steps(&mut app), 1);
    assert!(opening(&mut app).is_empty());
}

#[test]
fn less_motion_opens_menus_at_once() {
    let mut app = opening_app();
    enter(&mut app, "options");
    assert_eq!(opening(&mut app).len(), 1);
    let less = |app: &mut App| {
        app.world_mut()
            .resource_mut::<crate::texts::InterfaceSettings>()
            .less_motion = true;
    };
    less(&mut app);
    app.update();
    app.update();
    assert!(opening(&mut app).is_empty(), "the one that was opening");
    let done = named(&mut app, "done");
    let place = app.world().get::<UiTransform>(done).unwrap();
    assert_eq!(*place, UiTransform::IDENTITY);
    escape(&mut app);
    assert!(opening(&mut app).is_empty());
}

/// The field of the search, where `text` is typed.
fn look_for(app: &mut App, text: &str) -> Entity {
    let world = app.world_mut();
    let mut fields = world.query_filtered::<Entity, With<search::SearchField>>();
    let field = fields.single(world).unwrap();
    replace(&mut world.get_mut::<EditableText>(field).unwrap(), text);
    app.update();
    field
}

/// Ctrl+F goes to the search and Enter to the first world found, which it does not play.
#[test]
fn the_search_is_used_from_the_keyboard() {
    let mut app = app();
    enter(&mut app, "solo");
    show_worlds(&mut app, &["a", "b", "c"]);
    tap(&mut app, KeyCode::KeyF);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::ControlLeft);
    let field = look_for(&mut app, "");
    assert_ne!(focused(&app), Some(field), "the letter alone");
    tap(&mut app, KeyCode::KeyF);
    assert_eq!(focused(&app), Some(field));
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(KeyCode::ControlLeft);

    look_for(&mut app, "world b");
    assert_eq!(focused(&app), Some(field), "while the list changes");
    for key in [KeyCode::Enter, KeyCode::ArrowDown] {
        focus_on(&mut app, field);
        tap(&mut app, key);
        app.update();
        assert_eq!(on(&app), "play:b", "{key:?}");
    }
    let play = named(&mut app, "play:b");
    let waits = app.world().get::<bevy::ui::InteractionDisabled>(play);
    assert!(waits.is_none(), "nothing was started");
}

/// Escape answers the question, then empties the search, then leaves; the row keeps the focus.
#[test]
fn escape_empties_the_search_after_the_question_and_before_the_menu() {
    let mut app = app();
    enter(&mut app, "solo");
    show_worlds(&mut app, &["a", "b", "c"]);
    let field = look_for(&mut app, "world b");
    let typed = |app: &App| {
        let text = app.world().get::<EditableText>(field).unwrap();
        text.value().to_string()
    };
    enter(&mut app, "delete:b");
    assert_eq!(on(&app), "cancel-delete");
    escape(&mut app);
    assert_eq!(
        (on(&app).as_str(), typed(&app).as_str()),
        ("delete:b", "world b")
    );
    escape(&mut app);
    assert_eq!((on(&app).as_str(), typed(&app).as_str()), ("delete:b", ""));
    assert_eq!(screen(&app), MenuScreen::Solo);
    named(&mut app, "play:a");
    escape(&mut app);
    assert_eq!(screen(&app), MenuScreen::Main);

    // From the field itself, which keeps the keyboard.
    enter(&mut app, "solo");
    let field = look_for(&mut app, "world c");
    focus_on(&mut app, field);
    escape(&mut app);
    app.update();
    assert_eq!(screen(&app), MenuScreen::Solo);
    assert_eq!(focused(&app), Some(field));
}

/// The way round of the order is kept in the settings, the words searched nowhere.
#[test]
fn the_order_of_the_worlds_is_remembered() {
    let mut app = app();
    enter(&mut app, "solo");
    show_worlds(&mut app, &["a", "b"]);
    look_for(&mut app, "world");
    enter(&mut app, "reverse-order");
    let key = SettingKey::new("interface", "world_order_reversed");
    let store = app.world().resource::<crate::settings::SettingsStore>();
    assert_eq!(store.own_value(key), Some(FieldValue::Bool(true)));
    let settings = app.world().resource::<crate::texts::InterfaceSettings>();
    assert!(settings.world_order_reversed);
}

/// Solo over the worlds `0` to 999, the focus on the button `name`, which its list was brought to.
fn far_down(name: &str) -> App {
    let mut app = app();
    enter(&mut app, "solo");
    let ids: Vec<String> = (0..1_000).map(|id| id.to_string()).collect();
    show_worlds(
        &mut app,
        &ids.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    let (_, id) = name.split_once(':').unwrap();
    assert!(crate::ui::long::reach(app.world_mut(), id));
    app.update();
    let button = named(&mut app, name);
    focus_on(&mut app, button);
    app
}

fn is_there(app: &mut App, name: &str) -> bool {
    let world = app.world_mut();
    let mut buttons = world.query::<&UiButton>();
    buttons.iter(world).any(|button| button.name == name)
}

/// The question about a world far down a long list, answered no, then yes: its row, then the next.
#[test]
fn a_question_far_down_a_long_list_comes_back_to_its_row() {
    let mut app = far_down("delete:500");
    tap(&mut app, KeyCode::Enter);
    app.update();
    assert_eq!(on(&app), "cancel-delete");
    assert!(!is_there(&mut app, "play:500"), "the question alone");
    escape(&mut app);
    assert_eq!(on(&app), "delete:500");
    enter(&mut app, "delete:500");
    enter(&mut app, "confirm-delete");
    assert_eq!(on(&app), "delete:500", "until it is gone");
    let list = &mut app.world_mut().resource_mut::<WorldList>().worlds;
    list.retain(|world| world.id != "500");
    app.update();
    assert_eq!(on(&app), "delete:501");
    assert!(is_there(&mut app, "play:502"));
}

/// The keys of a list, short or long, go to the same button of another world, and play none.
#[test]
fn the_keys_go_from_world_to_world() {
    let mut app = far_down("delete:500");
    for (key, to) in [
        (KeyCode::ArrowDown, "delete:501"),
        (KeyCode::ArrowUp, "delete:500"),
        (KeyCode::End, "delete:999"),
        (KeyCode::ArrowDown, "delete:999"),
        (KeyCode::Home, "delete:0"),
        (KeyCode::ArrowUp, "delete:0"),
    ] {
        tap(&mut app, key);
        app.update();
        assert_eq!(on(&app), to, "{key:?}");
    }
    show_worlds(&mut app, &["a", "b", "c"]);
    let button = named(&mut app, "play:a");
    focus_on(&mut app, button);
    for (key, to) in [
        (KeyCode::ArrowDown, "play:b"),
        (KeyCode::End, "play:c"),
        (KeyCode::Home, "play:a"),
        (KeyCode::PageDown, "play:c"),
        (KeyCode::PageUp, "play:a"),
    ] {
        tap(&mut app, key);
        app.update();
        assert_eq!(on(&app), to, "{key:?}");
    }
    assert_eq!(screen(&app), MenuScreen::Solo);
}

/// A menu that still opens and a button that still passes to another state do not mind rows that come and go; the
/// button built again starts as any other.
#[test]
fn rows_come_and_go_while_things_move() {
    use bevy::picking::hover::Hovered;
    let mut app = opening_app();
    enter(&mut app, "solo");
    let ids: Vec<String> = (0..1_000).map(|id| id.to_string()).collect();
    show_worlds(
        &mut app,
        &ids.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    assert!(!opening(&mut app).is_empty(), "it opens still");
    for id in ["400", "10", "900", "400"] {
        assert!(crate::ui::long::reach(app.world_mut(), id));
        app.update();
        let play = named(&mut app, &format!("play:{id}"));
        assert_eq!(app.world().get::<Hovered>(play), Some(&Hovered(false)));
        app.world_mut().entity_mut(play).insert(Hovered(true));
        wait(&mut app, 3);
    }
    wait(&mut app, 35);
    assert!(opening(&mut app).is_empty());
    assert!(is_there(&mut app, "play:400") && !is_there(&mut app, "play:900"));
}

/// Solo over three worlds, its order chosen by the element `kind` of a look.
fn ordered_by(kind: &str) -> App {
    fn put(element: &mut Element, kind: &ElementKind) -> usize {
        let is_it = matches!(&element.kind, ElementKind::Cycler { of } if of == "sort");
        if is_it {
            element.kind = kind.clone();
        }
        let inside = element.children.iter_mut().map(|child| put(child, kind));
        usize::from(is_it) + inside.sum::<usize>()
    }
    let mut app = app();
    let kind: Element = ron::from_str(&format!("(kind: {kind})")).unwrap();
    let mut menus = app.world_mut().resource_mut::<Menus>();
    let solo = Arc::make_mut(&mut menus.0.get_mut("solo").unwrap().look);
    assert_eq!(put(&mut solo.root, &kind.kind), 1);
    enter(&mut app, "solo");
    show_worlds(&mut app, &["b", "a", "locked"]);
    app
}

fn order(app: &App) -> &'static str {
    let settings = app.world().resource::<crate::texts::InterfaceSettings>();
    settings.world_order.name()
}

/// A list that opens says what a cycler would: the order changes once, at the choice, and the keyboard is back on
/// its button.
#[test]
fn an_order_is_chosen_in_a_list_that_opens() {
    let mut app = ordered_by(r#"Dropdown(of: "sort")"#);
    let first = order(&app);
    enter(&mut app, "sort");
    assert_eq!(on(&app), "sort:0", "on the choice made");
    tap(&mut app, KeyCode::ArrowDown);
    assert_eq!((on(&app).as_str(), order(&app)), ("sort:1", first));
    // Escape closes it alone, and chooses nothing.
    escape(&mut app);
    assert_eq!((on(&app).as_str(), order(&app)), ("sort", first));
    assert_eq!(screen(&app), MenuScreen::Solo);
    assert!(!is_there(&mut app, "sort:1"));
    enter(&mut app, "sort");
    tap(&mut app, KeyCode::Tab);
    assert_eq!((on(&app).as_str(), order(&app)), ("sort", first));

    enter(&mut app, "sort");
    enter(&mut app, "sort:1");
    app.update();
    assert_ne!(order(&app), first);
    assert_eq!(on(&app), "sort");
    enter(&mut app, "sort");
    assert_eq!(on(&app), "sort:1", "the new one");
}

/// What is under an open list may change or go: nothing is chosen, and one Escape does one thing.
#[test]
fn an_open_list_goes_with_what_it_is_over() {
    let mut app = ordered_by(r#"Dropdown(of: "sort")"#);
    let first = order(&app);
    enter(&mut app, "sort");
    show_worlds(&mut app, &["c"]);
    assert_eq!((on(&app).as_str(), order(&app)), ("sort", first));
    assert!(!is_there(&mut app, "sort:0"));

    // Something else takes the keyboard.
    enter(&mut app, "sort");
    let play = named(&mut app, "play:c");
    focus_on(&mut app, play);
    app.update();
    assert!(!is_there(&mut app, "sort:0"));
    assert_eq!(on(&app), "play:c");

    // Something is asked over every screen: answered, the keyboard is back.
    enter(&mut app, "sort");
    let exclusive = FieldValue::Text("exclusive".to_owned());
    let mode = SettingKey::new("video", "display_mode");
    change_setting(app.world_mut(), mode, Some(exclusive), Save::Now).unwrap();
    app.update();
    assert_eq!(on(&app), "revert-display");
    assert!(!is_there(&mut app, "sort:0"));
    escape(&mut app);
    assert_eq!((on(&app).as_str(), order(&app)), ("sort", first));
}

/// Radio buttons: one stop for Tab, the arrows choose, and the keyboard follows.
#[test]
fn an_order_is_chosen_among_radio_buttons() {
    let mut app = ordered_by(r#"Radio(of: "sort")"#);
    let first = order(&app);
    let stops = |app: &mut App| -> Vec<String> {
        let world = app.world_mut();
        let mut buttons =
            world.query::<(&UiButton, &bevy::input_focus::tab_navigation::TabIndex)>();
        let radio = buttons
            .iter(world)
            .filter(|(button, index)| button.name.starts_with("sort:") && index.0 >= 0);
        radio.map(|(button, _)| button.name.clone()).collect()
    };
    assert_eq!(stops(&mut app), ["sort:0"]);
    let button = named(&mut app, "sort:0");
    focus_on(&mut app, button);
    tap(&mut app, KeyCode::ArrowRight);
    app.update();
    assert_ne!(order(&app), first);
    assert_eq!(on(&app), "sort:1");
    assert_eq!(stops(&mut app), ["sort:1"]);
    tap(&mut app, KeyCode::ArrowLeft);
    tap(&mut app, KeyCode::ArrowLeft);
    app.update();
    assert_eq!((on(&app).as_str(), order(&app)), ("sort:0", first));
}

/// A question asked in a menu keeps the keyboard whatever is tried: the search, by its keys or by a click, does not
/// take it, and no answer is given by it.
#[test]
fn a_question_is_not_left_by_the_search() {
    let mut app = app();
    enter(&mut app, "solo");
    show_worlds(&mut app, &["a", "b"]);
    enter(&mut app, "delete:b");
    let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
    keys.press(KeyCode::ControlLeft);
    tap(&mut app, KeyCode::KeyF);
    app.update();
    assert_eq!(on(&app), "cancel-delete");
    let field = look_for(&mut app, "");
    focus_on(&mut app, field);
    app.update();
    assert_eq!(on(&app), "cancel-delete");
    assert!(is_there(&mut app, "confirm-delete"), "still asked");
}
