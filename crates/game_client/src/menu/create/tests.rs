//! The creation form headless: its values read and checked, Create (or Enter in a field)
//! asks the binary and returns to the list, an empty name says why and asks nothing.

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy::input_focus::FocusedInput;
use bevy::text::EditableText;
use bevy::window::Window;

use super::super::title::tests::{Requests, menu_app, press, screen, texts};
use super::*;

fn form_app() -> App {
    form_app_with(InstalledGames::default())
}

/// [`form_app`], the binary having these games to offer.
fn form_app_with(installed: InstalledGames) -> App {
    let mut app = menu_app(true, None);
    app.insert_resource(installed).add_plugins((
        bevy::ui_widgets::CheckboxPlugin,
        crate::ui::switch::plugin,
        crate::ui::cycler::plugin,
    ));
    press(&mut app, "solo");
    app.update();
    press(&mut app, "new-world");
    app.update();
    assert_eq!(screen(&app), MenuScreen::CreateWorld);
    app.world_mut().resource_mut::<Requests>().0.clear();
    app
}

fn field(app: &mut App, name: &str) -> Entity {
    let world = app.world_mut();
    world
        .query::<(Entity, &UiField)>()
        .iter(world)
        .find(|(_, field)| field.name == name)
        .map(|(entity, _)| entity)
        .unwrap_or_else(|| panic!("no field `{name}`"))
}

fn type_in(app: &mut App, name: &str, text: &str) {
    let entity = field(app, name);
    app.world_mut()
        .get_mut::<EditableText>(entity)
        .unwrap()
        .editor
        .set_text(text);
}

#[test]
fn the_form_checks_the_name_and_reads_the_seed() {
    assert_eq!(
        read_form("  My World ", ""),
        Ok(("My World".to_owned(), None))
    );
    assert_eq!(read_form("A", "42"), Ok(("A".to_owned(), Some(42))));
    assert!(read_form("   ", "").is_err());
    assert!(read_form("A", "18446744073709551616").is_err(), "past u64");
}

#[test]
fn create_asks_with_the_default_name_and_a_random_seed_then_shows_the_list() {
    let mut app = form_app();
    press(&mut app, "create");
    app.update();
    // Then the list, shown again, asks for the worlds.
    assert_eq!(
        app.world().resource::<Requests>().0,
        [
            SoloRequest::Create {
                name: "New World".to_owned(),
                seed: None,
                allow_cheats: false,
                mode: None,
                on_death: None,
                game: None,
                packs: Vec::new(),
            },
            SoloRequest::Refresh
        ]
    );
    assert_eq!(screen(&app), MenuScreen::Solo);
}

#[test]
fn an_empty_name_says_why_and_asks_nothing() {
    let mut app = form_app();
    type_in(&mut app, "world-name", "   ");
    press(&mut app, "create");
    app.update();
    assert!(app.world().resource::<Requests>().0.is_empty());
    assert_eq!(screen(&app), MenuScreen::CreateWorld);
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "give the world a name")
    );
}

/// Either Enter key: the numeric keypad's did nothing before.
#[test]
fn enter_in_a_field_sends_the_form() {
    for key in [KeyCode::Enter, KeyCode::NumpadEnter] {
        enter_sends_the_form(key);
    }
}

fn enter_sends_the_form(key_code: KeyCode) {
    let mut app = form_app();
    type_in(&mut app, "world-name", "Viking Bay");
    type_in(&mut app, "seed", "123");
    let seed = field(&mut app, "seed");
    // A real window: the event bubbles up to it and stops there.
    let window = app.world_mut().spawn(Window::default()).id();
    app.world_mut().trigger(FocusedInput::new(
        seed,
        KeyboardInput {
            key_code,
            logical_key: Key::Enter,
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window,
        },
        window,
    ));
    app.update();
    assert_eq!(
        app.world().resource::<Requests>().0,
        [
            SoloRequest::Create {
                name: "Viking Bay".to_owned(),
                seed: Some(123),
                allow_cheats: false,
                mode: None,
                on_death: None,
                game: None,
                packs: Vec::new(),
            },
            SoloRequest::Refresh
        ]
    );
}

#[test]
fn cancel_returns_to_the_list_without_asking() {
    let mut app = form_app();
    press(&mut app, "cancel");
    app.update();
    assert_eq!(
        app.world().resource::<Requests>().0,
        [SoloRequest::Refresh],
        "only the list's own refresh"
    );
    assert_eq!(screen(&app), MenuScreen::Solo);
}

/// Enter and a click in one frame (the screen changes the next one) create one world.
#[test]
fn the_form_is_sent_once_per_visit() {
    let mut app = form_app();
    let create = super::super::title::tests::button(&mut app, "create").unwrap();
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: create });
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: create });
    app.update();
    let creates = app
        .world()
        .resource::<Requests>()
        .0
        .iter()
        .filter(|request| matches!(request, SoloRequest::Create { .. }))
        .count();
    assert_eq!(creates, 1);
}

/// A click focuses the field it lands on, as in the real game: `PointerFocusPlugin` asks with a
/// bubbling `AcquireFocus`, which only a `TabIndex` entity takes; otherwise it reaches the
/// window, which clears the focus (click outside to unfocus). Failed without the fields'
/// `TabIndex`: a click took the focus away and nothing could be typed (the fields had only
/// been filled by `game/menu fill` and in tests, never typed into).
#[test]
fn clicking_a_field_focuses_it() {
    use bevy::input_focus::pointer_focus::PointerFocusPlugin;
    use bevy::input_focus::{AcquireFocus, InputFocus};
    use bevy::window::PrimaryWindow;

    let mut app = form_app();
    app.add_plugins(PointerFocusPlugin);
    let window = app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow))
        .id();
    for name in ["world-name", "seed"] {
        let target = field(&mut app, name);
        app.world_mut().trigger(AcquireFocus {
            focused_entity: target,
            window,
        });
        app.world_mut().flush();
        assert_eq!(
            app.world().resource::<InputFocus>().get(),
            Some(target),
            "{name}"
        );
    }
}

/// The whole form stands on the smallest screen the menus are made for, with a line under the mode.
#[test]
fn the_form_stands_on_a_small_screen() {
    use super::super::title::tests::button;
    use crate::ui::test_support::{add_layout, bounds};

    let mut app = menu_app(true, None);
    add_layout(&mut app, UVec2::new(1280, 720));
    let survival = GameChoice {
        modes: vec![ModeChoice {
            id: "ns:hard".to_owned(),
            proposes_cheats: false,
        }],
        first_mode: Some("ns:hard".to_owned()),
        ..game("survival", &[])
    };
    app.insert_resource(InstalledGames(vec![survival]));
    let words = r#"(texts: {"ns.mode.hard.about": "A line about it."})"#;
    app.insert_resource(crate::texts::texts_of(
        "en",
        &[
            (
                "mossholm",
                "en.ron",
                include_str!("../../../../../content/mossholm/assets/lang/en.ron"),
            ),
            ("ns", "en.ron", words),
        ],
    ));
    press(&mut app, "solo");
    app.update();
    press(&mut app, "new-world");
    app.update();
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "A line about it.")
    );
    let world = app.world_mut();
    let title = (world.query::<(Entity, &Text)>().iter(world))
        .find(|(_, text)| text.0 == "New world")
        .map(|(entity, _)| entity)
        .unwrap();
    assert!(bounds(&app, title).min.y >= 0.0);
    for name in ["create", "cancel"] {
        let at = button(&mut app, name).unwrap();
        let at = bounds(&app, at);
        assert!(at.max.y <= 720.0, "{name}: {at:?}");
    }
}

/// "Allow cheats" is off on every visit; the toggle says its state and the world
/// is asked with it.
#[test]
fn the_cheats_toggle_is_off_by_default_and_asks_with_its_state() {
    let mut app = form_app();
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "Allow cheats: OFF")
    );
    press(&mut app, "allow-cheats");
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "Allow cheats: ON")
    );
    press(&mut app, "create");
    app.update();
    assert_eq!(
        app.world().resource::<Requests>().0.first(),
        Some(&SoloRequest::Create {
            name: "New World".to_owned(),
            seed: None,
            allow_cheats: true,
            mode: None,
            on_death: None,
            game: None,
            packs: Vec::new(),
        })
    );
    // A new visit starts off again.
    press(&mut app, "new-world");
    app.update();
    assert_eq!(screen(&app), MenuScreen::CreateWorld);
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "Allow cheats: OFF")
    );
    app.world_mut().resource_mut::<Requests>().0.clear();
    press(&mut app, "create");
    app.update();
    assert!(matches!(
        app.world().resource::<Requests>().0.first(),
        Some(SoloRequest::Create {
            allow_cheats: false,
            ..
        })
    ));
}

/// A game and the packs that can be added to it, each titled after its id.
fn game(id: &str, add_ons: &[&str]) -> GameChoice {
    GameChoice {
        id: id.to_owned(),
        title: format!("The {id}"),
        on_death: OnDeath::Keep,
        modes: Vec::new(),
        first_mode: None,
        add_ons: add_ons
            .iter()
            .map(|id| AddOnChoice {
                id: (*id).to_owned(),
                title: format!("The {id}"),
                modes: Vec::new(),
            })
            .collect(),
    }
}

/// The game and the packs the form asks for.
fn asked(app: &App) -> (Option<String>, Vec<String>) {
    match app.world().resource::<Requests>().0.first() {
        Some(SoloRequest::Create { game, packs, .. }) => (game.clone(), packs.clone()),
        other => panic!("no world asked for: {other:?}"),
    }
}

/// ADR 0091: what the game proposes for the stacks of who dies is shown, and another choice goes with the
/// new world, whatever the game.
#[test]
fn what_becomes_of_the_stacks_of_the_dead_is_the_games_until_chosen() {
    let survival = GameChoice {
        on_death: OnDeath::Drop,
        ..game("survival", &[])
    };
    let mut app = form_app_with(InstalledGames(vec![survival]));
    let shows = |app: &mut App, words: &str| texts(app).iter().any(|text| text == words);
    assert!(shows(&mut app, "Items at death: DROPPED"));
    press(&mut app, "on-death");
    app.update();
    assert!(shows(&mut app, "Items at death: KEPT"));
    press(&mut app, "create");
    assert!(matches!(
        app.world().resource::<Requests>().0.first(),
        Some(SoloRequest::Create {
            on_death: Some(OnDeath::Keep),
            ..
        })
    ));
}

/// ADR 0099: the mode is the game's until another is chosen, a pack's own is there while the pack is, and the mode
/// proposes cheats until the player says.
#[test]
fn the_mode_is_the_games_until_chosen_and_proposes_cheats() {
    let mode = |id: &str, proposes_cheats| ModeChoice {
        id: id.to_owned(),
        proposes_cheats,
    };
    let mut survival = GameChoice {
        modes: vec![mode("survival:free", true), mode("survival:hard", false)],
        first_mode: Some("survival:hard".to_owned()),
        ..game("survival", &["lamps"])
    };
    // As the binary says them: with those of the game it depends on.
    survival.add_ons[0].modes = vec![mode("survival:hard", false), mode("lamps:lit", false)];
    let mut app = form_app_with(InstalledGames(vec![survival]));
    let shows = |app: &mut App, words: &str| texts(app).iter().any(|text| text == words);
    assert!(shows(&mut app, "Game mode: Hard"));
    assert!(shows(&mut app, "Allow cheats: OFF"));
    press(&mut app, "mode");
    app.update();
    assert!(shows(&mut app, "Game mode: Free"), "back to the first");
    assert!(shows(&mut app, "Allow cheats: ON"));
    // The player's own word on cheats stays, whatever the mode.
    press(&mut app, "allow-cheats");
    press(&mut app, "mode");
    press(&mut app, "mode");
    app.update();
    assert!(shows(&mut app, "Game mode: Free"));
    assert!(shows(&mut app, "Allow cheats: OFF"));

    // Chosen with its pack, then the pack taken off.
    press(&mut app, "pack:lamps");
    press(&mut app, "mode");
    press(&mut app, "mode");
    app.update();
    assert!(shows(&mut app, "Game mode: Lit"), "{:?}", texts(&mut app));
    press(&mut app, "pack:lamps");
    app.update();
    assert!(shows(&mut app, "Game mode: Hard"));
    press(&mut app, "create");
    assert!(matches!(
        app.world().resource::<Requests>().0.first(),
        Some(SoloRequest::Create { mode: Some(mode), allow_cheats: false, .. })
            if mode == "survival:hard"
    ));
}

/// ADR 0072: with one game and nothing to add to it, the form asks nothing more than before.
#[test]
fn a_single_game_without_packs_asks_no_question() {
    let mut app = form_app_with(InstalledGames(vec![game("survival", &[])]));
    let shown = texts(&mut app);
    assert!(!shown.iter().any(|text| text == "Game" || text == "Packs"));
    press(&mut app, "create");
    assert_eq!(asked(&app), (Some("survival".to_owned()), Vec::new()));
}

/// ADR 0072: each pack that fits the game is a switch, off until the player says otherwise.
#[test]
fn the_packs_switched_on_go_with_the_new_world() {
    let installed = InstalledGames(vec![game("survival", &["bridges", "lamps", "wires"])]);
    let mut app = form_app_with(installed);
    assert!(!texts(&mut app).iter().any(|text| text == "Game"));
    for pack in ["wires", "bridges", "lamps", "bridges"] {
        press(&mut app, &format!("pack:{pack}"));
        app.update();
    }
    press(&mut app, "create");
    assert_eq!(
        asked(&app),
        (
            Some("survival".to_owned()),
            vec!["lamps".to_owned(), "wires".to_owned()]
        )
    );
    // A new visit starts from none again.
    app.update();
    press(&mut app, "new-world");
    app.update();
    app.world_mut().resource_mut::<Requests>().0.clear();
    press(&mut app, "create");
    assert!(asked(&app).1.is_empty());
}

/// Audit 2, COMPOSANTS-01b: with two games installed the form asks which; another game takes the
/// packs chosen for the first off, and shows its own.
#[test]
fn several_games_are_asked_for_with_their_own_packs() {
    use super::super::title::tests::button;

    let installed = InstalledGames(vec![
        game("survival", &["lamps"]),
        game("creative", &["easel"]),
    ]);
    let mut app = form_app_with(installed);
    assert!(texts(&mut app).iter().any(|text| text == "The survival"));
    press(&mut app, "pack:lamps");
    press(&mut app, "game:next");
    app.update();
    assert!(texts(&mut app).iter().any(|text| text == "The creative"));
    assert!(button(&mut app, "pack:lamps").is_none());
    press(&mut app, "pack:easel");
    press(&mut app, "create");
    assert_eq!(
        asked(&app),
        (Some("creative".to_owned()), vec!["easel".to_owned()])
    );
}

/// Audit 2, CLIENT-03: the form, its switches and its refusals speak the player's language, its
/// games and packs keep their titles.
#[test]
fn the_form_speaks_the_players_language() {
    let mut app = menu_app(true, None);
    let words = r#"(texts: {
        "mossholm.create.name": "Zu",
        "mossholm.create.no_name": "Zu ka",
        "mossholm.create.cheats_on": "Mira ON",
        "mossholm.create.packs": "Lopa",
        "mossholm.options.off": "NEP",
    })"#;
    app.insert_resource(crate::texts::texts_of(
        "xx",
        &[("mossholm", "xx.ron", words)],
    ))
    .insert_resource(InstalledGames(vec![game("survival", &["lamps"])]));
    press(&mut app, "solo");
    app.update();
    press(&mut app, "new-world");
    app.update();
    press(&mut app, "allow-cheats");
    type_in(&mut app, "world-name", " ");
    press(&mut app, "create");
    app.update();
    let shown = texts(&mut app);
    for word in ["Zu", "Zu ka", "Mira ON", "Lopa", "NEP", "The lamps"] {
        assert!(shown.iter().any(|text| text == word), "{word}: {shown:?}");
    }
}

/// The shipped form in every window, with all it may hold: two games, a mode and packs to add.
#[test]
fn everything_of_the_shipped_form_can_be_used() {
    use crate::ui::test_support::{
        WINDOWS, add_layout, add_layout_of_menus, assert_reachable, show_in, wear_shipped,
    };

    let mut app = menu_app(true, None);
    add_layout_of_menus(&mut app);
    wear_shipped(&mut app);
    app.add_plugins((
        bevy::ui_widgets::CheckboxPlugin,
        crate::ui::switch::plugin,
        crate::ui::cycler::plugin,
    ));
    add_layout(&mut app, UVec2::new(1280, 720));
    let first = GameChoice {
        modes: vec![ModeChoice {
            id: "ns:hard".to_owned(),
            proposes_cheats: false,
        }],
        first_mode: Some("ns:hard".to_owned()),
        ..game("first", &["trees", "rivers", "caves"])
    };
    app.insert_resource(InstalledGames(vec![first, game("second", &[])]));
    press(&mut app, "solo");
    app.update();
    press(&mut app, "new-world");
    app.update();
    assert_eq!(screen(&app), MenuScreen::CreateWorld);
    for size in WINDOWS {
        for factor in [0.5, 1.0, 1.5] {
            show_in(&mut app, size, factor);
            assert_reachable(&mut app, &format!("{size} at {factor}"));
        }
    }
}

/// Half a name typed, its last word selected: the same once the window made the form compact, and again.
#[test]
fn a_name_half_typed_stays_through_a_resize() {
    use bevy::input_focus::{FocusCause, InputFocus};
    use bevy::text::TextEdit;

    use crate::ui::test_support::{add_layout, add_layout_of_menus, bounds, show_in, wear_shipped};

    let mut app = menu_app(true, None);
    add_layout_of_menus(&mut app);
    wear_shipped(&mut app);
    add_layout(&mut app, UVec2::new(1280, 720));
    press(&mut app, "solo");
    app.update();
    press(&mut app, "new-world");
    app.update();
    let name = field(&mut app, "world-name");
    type_in(&mut app, "world-name", "Viking Bay");
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(name, FocusCause::Navigated);
    {
        let mut text = app.world_mut().get_mut::<EditableText>(name).unwrap();
        text.queue_edit(TextEdit::TextEnd(false));
        text.queue_edit(TextEdit::WordLeft(true));
    }
    show_in(&mut app, UVec2::new(1280, 720), 1.0);
    let held = |app: &App| {
        let text = app.world().get::<EditableText>(name).unwrap();
        let selection = text.editor.raw_selection();
        (
            text.value().to_string(),
            selection.anchor().index(),
            selection.focus().index(),
        )
    };
    let (before, wide) = (held(&app), bounds(&app, name));
    assert_eq!(before.0, "Viking Bay");
    assert_ne!(before.1, before.2, "a word is selected");
    for size in [
        (640, 360),
        (1280, 720),
        (800, 900),
        (1280, 360),
        (1280, 720),
    ] {
        show_in(&mut app, UVec2::from(size), 1.0);
        assert_eq!(held(&app), before, "{size:?}");
        assert_eq!(field(&mut app, "world-name"), name, "{size:?}: built again");
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(name));
    }
    assert_eq!(bounds(&app, name), wide, "one window, one layout");
}
