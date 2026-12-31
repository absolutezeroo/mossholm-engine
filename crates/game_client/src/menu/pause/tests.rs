//! The pause menu headless: Escape opens and closes it in game only, Resume closes it, the
//! quit button leaves the session once and says what leaving does, and the pause, its screen
//! and `LocalWorld` end with the session.

use bevy::camera_controller::free_camera::FreeCameraState;
use bevy::input_focus::{FocusCause, InputFocus, InputFocusPlugin};
use bevy::text::EditableText;

use super::super::title::tests::{button, press, texts};
use super::*;
use crate::ClientPhase;
use crate::app_state::AppState;

/// The `LeaveSession`s triggered so far.
#[derive(Resource, Default)]
struct Leaves(u32);

/// The menus and the session lifecycle headless, on the title; `local`: the session plays a
/// world in this process (the `game` binary inserts `LocalWorld` when it starts its server).
fn pause_app(local: bool) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        InputFocusPlugin,
        crate::app_state::plugin,
        crate::session::plugin,
        crate::ui::theme::plugin,
        crate::menu::plugin,
        crate::lan::plugin,
    ))
    // The net plugin's in the real app.
    .add_sub_state::<ClientPhase>()
    .init_resource::<ButtonInput<KeyCode>>()
    .init_resource::<Leaves>()
    .add_observer(
        |_leave: On<'_, '_, LeaveSession>, mut leaves: ResMut<'_, Leaves>| {
            leaves.0 += 1;
        },
    );
    if local {
        app.insert_resource(LocalWorld);
    }
    app.update();
    app
}

/// Enters a session, in `phase` (`follow_phase`'s job in the real app), the local player there:
/// the loading screen is gone, and Escape no longer its Cancel.
fn enter_session(app: &mut App, phase: ClientPhase) {
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(phase);
    app.world_mut().spawn(crate::local_player::LocalPlayer);
    app.update();
}

/// Presses `key` for one frame (no `InputPlugin` here to clear it).
fn tap(app: &mut App, key: KeyCode) {
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(key);
    app.update();
    let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
    keys.release(key);
    keys.clear();
}

fn pause(app: &App) -> Option<Pause> {
    app.world()
        .get_resource::<State<Pause>>()
        .map(|pause| *pause.get())
}

fn app_state(app: &App) -> AppState {
    *app.world().resource::<State<AppState>>().get()
}

#[test]
fn escape_in_game_opens_the_pause_and_escape_or_resume_closes_it() {
    let mut app = pause_app(false);
    enter_session(&mut app, ClientPhase::InGame);
    assert_eq!(pause(&app), Some(Pause::Running));
    assert!(button(&mut app, "resume").is_none());

    tap(&mut app, KeyCode::Escape);
    assert_eq!(pause(&app), Some(Pause::Paused));
    assert!(texts(&mut app).iter().any(|text| text == "Paused"));
    assert!(button(&mut app, "resume").is_some());
    assert!(button(&mut app, "quit-to-title").is_some());

    tap(&mut app, KeyCode::Escape);
    assert_eq!(pause(&app), Some(Pause::Running));
    assert!(
        button(&mut app, "resume").is_none(),
        "the screen goes with the pause"
    );

    tap(&mut app, KeyCode::Escape);
    press(&mut app, "resume");
    assert_eq!(pause(&app), Some(Pause::Running));
    assert!(button(&mut app, "quit-to-title").is_none());
    assert_eq!(app.world().resource::<Leaves>().0, 0, "nobody left");
    assert_eq!(app_state(&app), AppState::Session);
}

/// Once as the pause opens over the game, never as the options are left for it.
#[test]
fn the_world_is_pictured_as_the_pause_opens() {
    #[derive(Resource, Default)]
    struct Pictures(u32);
    let mut app = pause_app(true);
    app.init_resource::<Pictures>().add_observer(
        |_: On<'_, '_, TakePicture>, mut pictures: ResMut<'_, Pictures>| pictures.0 += 1,
    );
    enter_session(&mut app, ClientPhase::InGame);
    let taken = |app: &App| app.world().resource::<Pictures>().0;
    assert_eq!(taken(&app), 0);
    tap(&mut app, KeyCode::Escape);
    assert_eq!(taken(&app), 1);
    press(&mut app, "options");
    app.update();
    assert_eq!(pause(&app), Some(Pause::Options));
    tap(&mut app, KeyCode::Escape);
    assert_eq!(pause(&app), Some(Pause::Paused));
    assert_eq!(taken(&app), 1, "nothing was seen since");
    tap(&mut app, KeyCode::Escape);
    tap(&mut app, KeyCode::Escape);
    assert_eq!(taken(&app), 2);
}

#[test]
fn escape_opens_nothing_on_the_title_before_the_game_with_the_free_camera_or_while_typing() {
    let mut app = pause_app(false);
    tap(&mut app, KeyCode::Escape);
    assert_eq!(pause(&app), None, "the title has no pause");
    assert!(button(&mut app, "resume").is_none());

    enter_session(&mut app, ClientPhase::LoadingContent);
    tap(&mut app, KeyCode::Escape);
    assert_eq!(pause(&app), None, "not in game yet");

    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::InGame);
    app.update();
    // A private field: no struct literal.
    let mut free = FreeCameraState::default();
    free.enabled = true;
    let camera = app.world_mut().spawn(free).id();
    tap(&mut app, KeyCode::Escape);
    assert_eq!(
        pause(&app),
        Some(Pause::Running),
        "Escape only leaves the free camera"
    );
    app.world_mut()
        .get_mut::<FreeCameraState>(camera)
        .unwrap()
        .enabled = false;

    let field = app.world_mut().spawn(EditableText::new("")).id();
    app.insert_resource(InputFocus::from_entity(field));
    tap(&mut app, KeyCode::Escape);
    assert_eq!(pause(&app), Some(Pause::Running), "Escape is the field's");

    app.world_mut().resource_mut::<InputFocus>().clear();
    tap(&mut app, KeyCode::Escape);
    assert_eq!(pause(&app), Some(Pause::Paused));
}

/// The observer's commands apply later: two activations in one frame would leave twice
/// without the screen's own flag.
#[test]
fn quit_leaves_the_session_once() {
    let mut app = pause_app(false);
    enter_session(&mut app, ClientPhase::InGame);
    tap(&mut app, KeyCode::Escape);
    let quit = button(&mut app, "quit-to-title").unwrap();
    app.world_mut().trigger(Activate { entity: quit });
    app.world_mut().trigger(Activate { entity: quit });
    app.update();
    assert_eq!(app.world().resource::<Leaves>().0, 1);
    assert_eq!(app_state(&app), AppState::Leaving);
}

#[test]
fn the_quit_button_says_what_leaving_does() {
    for (local, label, other) in [
        (true, "Save and quit to title", "Disconnect"),
        (false, "Disconnect", "Save and quit to title"),
    ] {
        let mut app = pause_app(local);
        enter_session(&mut app, ClientPhase::InGame);
        tap(&mut app, KeyCode::Escape);
        let texts = texts(&mut app);
        assert!(texts.iter().any(|text| text == label), "{texts:?}");
        assert!(!texts.iter().any(|text| text == other), "{texts:?}");
    }
}

#[test]
fn the_pause_and_local_world_end_with_the_session() {
    let mut app = pause_app(true);
    enter_session(&mut app, ClientPhase::InGame);
    tap(&mut app, KeyCode::Escape);
    assert!(app.world().contains_resource::<LocalWorld>());

    press(&mut app, "quit-to-title");
    assert_eq!(app_state(&app), AppState::Leaving);
    assert_eq!(pause(&app), None);
    assert!(button(&mut app, "resume").is_none(), "the screen went too");
    assert!(
        !app.world().contains_resource::<LocalWorld>(),
        "removed by `SessionReset`"
    );
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(app_state(&app), AppState::Title);
    assert_eq!(app.world().resource::<Leaves>().0, 1);
}

/// The LAN line and button follow `LanStatus` (LAN-1b review): the button waits while opening,
/// comes back after a failure, goes once open (the focus moving to Resume), and the line says
/// each state. Any build offers it for a world this process runs.
#[test]
fn the_lan_line_and_button_follow_the_status() {
    use crate::lan::LanStatus;
    use bevy::ui::InteractionDisabled;

    let mut app = pause_app(true);
    enter_session(&mut app, ClientPhase::InGame);
    tap(&mut app, KeyCode::Escape);
    app.update();
    assert_eq!(pause(&app), Some(Pause::Paused));
    let button = button_named(&mut app, "open-lan");
    let line = {
        let world = app.world_mut();
        world
            .query_filtered::<Entity, With<LanLine>>()
            .single(world)
            .unwrap()
    };
    let resume = button_named(&mut app, "resume");
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(button, FocusCause::Navigated);
    let shown = |app: &App| app.world().get::<Text>(line).unwrap().0.clone();

    *app.world_mut().resource_mut::<LanStatus>() = LanStatus::Opening;
    app.update();
    assert!(app.world().entity(button).contains::<InteractionDisabled>());
    assert_eq!(shown(&app), "Opening to LAN...");

    *app.world_mut().resource_mut::<LanStatus>() =
        LanStatus::Failed("no network".to_owned().into());
    app.update();
    assert!(!app.world().entity(button).contains::<InteractionDisabled>());
    assert_eq!(shown(&app), "Could not open to LAN: no network");

    let address = "192.168.1.20:51234".parse().unwrap();
    *app.world_mut().resource_mut::<LanStatus>() = LanStatus::Open {
        address,
        code: 4_321,
    };
    app.update();
    assert!(
        app.world().get_entity(button).is_err(),
        "the button goes once open"
    );
    assert_eq!(
        shown(&app),
        "Open to LAN on 192.168.1.20:51234, access code 004321\n\
         Give them only to people on your network: anyone on it can read them.\n\
         The world's name is announced on your network.\n\
         Guests cannot join? Allow the game in your firewall for private networks, \
         and set this network's profile to private."
    );
    assert_eq!(app.world().resource::<InputFocus>().get(), Some(resume));
}

/// Against a remote server (no `LocalWorld`) the pause menu never offers to open the world.
#[test]
fn no_lan_button_against_a_remote_server() {
    let mut app = pause_app(false);
    enter_session(&mut app, ClientPhase::InGame);
    tap(&mut app, KeyCode::Escape);
    app.update();
    assert!(button(&mut app, "resume").is_some());
    assert!(button(&mut app, "open-lan").is_none());
}

fn button_named(app: &mut App, name: &str) -> Entity {
    button(app, name).unwrap_or_else(|| panic!("no button `{name}`"))
}

/// The shipped pause in every window, over a world of this computer.
#[test]
fn every_button_of_the_shipped_pause_can_be_used() {
    use crate::ui::test_support::{
        WINDOWS, add_layout, add_layout_of_menus, assert_reachable, show_in, wear_shipped,
    };

    let mut app = pause_app(true);
    add_layout_of_menus(&mut app);
    wear_shipped(&mut app);
    add_layout(&mut app, UVec2::new(1280, 720));
    enter_session(&mut app, ClientPhase::InGame);
    // Not by Escape: the layout brings Bevy's input, which forgets the keys these tests press by hand.
    app.world_mut()
        .resource_mut::<NextState<Pause>>()
        .set(Pause::Paused);
    app.update();
    assert_eq!(pause(&app), Some(Pause::Paused));
    for size in WINDOWS {
        for factor in [0.5, 1.0, 1.5] {
            show_in(&mut app, size, factor);
            assert_reachable(&mut app, &format!("{size} at {factor}"));
        }
    }
}
