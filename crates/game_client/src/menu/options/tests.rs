//! The options screen headless, driven with real keys and the widgets' own events: how it opens
//! and closes, a row per setting, changes applied, saved, refused and undone.

use std::time::Duration;

use bevy::input_focus::InputFocus;
use bevy::text::EditableText;
use bevy::ui_widgets::{SliderValue, ToggleChecked};

use super::rows::OfRow;
use super::*;
use crate::ClientPhase;
use crate::app_state::AppState;
use crate::debug_options::shown::When;
use crate::settings::{PackOptions, WrittenFiles, setting_fields, store_for_tests};
use crate::shading::fog::FogSettings;
use crate::ui::button::UiButton;
use crate::ui::slider::UiSlider;
use crate::ui::test_support::{add_layout, add_widgets, bounds, focus_on, focused, named, tap};
use crate::video_options::view_distance::ViewDistance;

const VIEW: SettingKey = SettingKey::new("", "view_distance");
const FOG_START: SettingKey = SettingKey::new("fog", "start_fraction");
const FOG_END: SettingKey = SettingKey::new("fog", "min_end");
const FIRST_PERSON: SettingKey = SettingKey::new("orbit_camera", "first_person");

pub(super) fn app(forced: Vec<(SettingKey, &'static str, FieldValue)>) -> (App, WrittenFiles) {
    app_with(forced, PackOptions::default())
}

/// [`app`] with what packs add.
pub(super) fn app_with(
    forced: Vec<(SettingKey, &'static str, FieldValue)>,
    packs: PackOptions,
) -> (App, WrittenFiles) {
    let (mut store, written) = store_for_tests(forced);
    store.declare(packs.settings);
    let mut app = App::new();
    app.insert_resource(ActionList::with_packs(&packs.actions));
    app.add_plugins((MinimalPlugins, crate::app_state::plugin));
    add_widgets(&mut app);
    app.add_plugins((
        crate::session::plugin,
        crate::menu::plugin,
        crate::lan::plugin,
        crate::settings::plugin,
    ))
    .add_sub_state::<ClientPhase>()
    .init_resource::<ViewDistance>()
    .init_resource::<FogSettings>()
    .init_resource::<crate::video_options::VideoSettings>()
    .init_resource::<crate::terrain::far::FarViewSettings>()
    // The settings insert them before the plugins; a change is copied into them.
    .init_resource::<crate::input::KeyBindings>()
    .insert_resource(store);
    app.update();
    (app, written)
}

/// Activates the button `name` as a click would, then lets the screen follow.
pub(super) fn press(app: &mut App, name: &str) {
    let entity = named(app, name);
    app.world_mut().trigger(Activate { entity });
    app.update();
    app.update();
}

/// The options opened from the title, on Advanced.
fn advanced(forced: Vec<(SettingKey, &'static str, FieldValue)>) -> (App, WrittenFiles) {
    let (mut app, written) = app(forced);
    press(&mut app, "options");
    press(&mut app, "tab:advanced");
    (app, written)
}

pub(super) fn is_open(app: &App) -> bool {
    app.world().contains_resource::<State<OptionsOpen>>()
}

fn screen(app: &App) -> MenuScreen {
    *app.world().resource::<State<MenuScreen>>().get()
}

fn pause(app: &App) -> Pause {
    *app.world().resource::<State<Pause>>().get()
}

/// The settings shown, by their Reset buttons.
fn shown(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let mut keys: Vec<String> = world
        .query::<&UiButton>()
        .iter(world)
        .filter_map(|button| button.name.strip_prefix("reset:").map(str::to_owned))
        .collect();
    keys.sort();
    keys
}

/// The widget of `key`'s row with the component `C`.
fn widget<C: Component>(app: &mut App, key: SettingKey) -> Entity {
    let reset = named(app, &format!("reset:{key}"));
    let row = app.world().get::<ChildOf>(reset).unwrap().parent();
    // The widget is in the node the look places it with.
    let mut inside = vec![row];
    while let Some(node) = inside.pop() {
        if app.world().get::<C>(node).is_some() && app.world().get::<OfRow>(node).is_some() {
            return node;
        }
        if let Some(children) = app.world().get::<Children>(node) {
            inside.extend(children.iter());
        }
    }
    panic!("no such widget for {key}")
}

fn field_text(app: &mut App, key: SettingKey) -> String {
    let field = widget::<EditableText>(app, key);
    let editable = app.world().get::<EditableText>(field).unwrap();
    editable.value().to_string()
}

/// Types `text` in `key`'s field, without leaving it.
fn type_in(app: &mut App, key: SettingKey, text: &str) {
    let field = widget::<EditableText>(app, key);
    focus_on(app, field);
    app.world_mut()
        .get_mut::<EditableText>(field)
        .unwrap()
        .editor
        .set_text(text);
}

fn value(app: &App, key: SettingKey) -> Option<FieldValue> {
    app.world().resource::<SettingsStore>().own_value(key)
}

pub(super) fn texts(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    world
        .query::<&Text>()
        .iter(world)
        .map(|text| text.0.clone())
        .collect()
}

fn slide(app: &mut App, key: SettingKey, travel: f32, is_final: bool) {
    let source = widget::<UiSlider>(app, key);
    app.world_mut().trigger(ValueChange {
        source,
        value: travel,
        is_final,
    });
    app.update();
}

/// What was written to the file, once the writer is idle.
fn files(app: &mut App, written: &WrittenFiles) -> Vec<String> {
    let mut store = app.world_mut().resource_mut::<SettingsStore>();
    assert!(store.flush(Duration::from_secs(5)));
    written.lock().unwrap().clone()
}

#[test]
fn the_title_opens_it_and_escape_or_done_goes_back_to_the_title() {
    let (mut app, _) = app(Vec::new());
    for leave in ["escape", "done"] {
        press(&mut app, "options");
        assert_eq!(screen(&app), MenuScreen::Options);
        assert!(is_open(&app));
        if leave == "escape" {
            tap(&mut app, KeyCode::Escape);
        } else {
            press(&mut app, "done");
        }
        app.update();
        assert_eq!(screen(&app), MenuScreen::Main, "{leave}");
        assert!(!is_open(&app));
        assert!(shown(&mut app).is_empty(), "the screen goes with the state");
    }
}

/// A player in the game, with no menu over it.
fn in_game() -> App {
    let (mut app, _) = app(Vec::new());
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::InGame);
    // The loading screen goes: Escape is no longer its Cancel.
    app.world_mut().spawn(crate::local_player::LocalPlayer);
    app.update();
    app
}

fn choose_what_f3_shows(app: &mut App) {
    app.world_mut().write_message(DebugAction::Choose);
    app.update();
    app.update();
}

/// What F3 shows, in the order of its page.
fn debug_rows(wanted: impl Fn(Entry) -> bool) -> Vec<String> {
    let mut keys: Vec<String> = (Entry::ALL.iter())
        .filter(|&&entry| wanted(entry))
        .map(|entry| entry.key().to_string())
        .collect();
    keys.sort();
    keys
}

/// F3+F6 goes straight to the Debug page and back to the game; from the pause too, and Escape is as ever.
#[test]
fn a_chord_opens_the_debug_page_over_the_game_and_closes_it() {
    let mut app = in_game();
    choose_what_f3_shows(&mut app);
    assert_eq!(pause(&app), Pause::Options);
    assert_eq!(shown(&mut app), debug_rows(|_| true));
    choose_what_f3_shows(&mut app);
    assert_eq!(pause(&app), Pause::Running);
    assert!(!is_open(&app));

    tap(&mut app, KeyCode::Escape);
    assert_eq!(pause(&app), Pause::Paused);
    choose_what_f3_shows(&mut app);
    assert_eq!(pause(&app), Pause::Options);
    tap(&mut app, KeyCode::Escape);
    assert_eq!(pause(&app), Pause::Paused);
}

/// Behind a screen that has the keys, and while the displays are arranged, the chord does nothing.
#[test]
fn the_chord_of_the_debug_page_waits_for_the_keys() {
    let mut app = in_game();
    let over = app
        .world_mut()
        .spawn(crate::player::input_gate::KeysTaken)
        .id();
    choose_what_f3_shows(&mut app);
    assert_eq!(pause(&app), Pause::Running);
    app.world_mut().despawn(over);
    app.world_mut()
        .resource_mut::<NextState<Pause>>()
        .set(Pause::Arranging);
    app.update();
    choose_what_f3_shows(&mut app);
    assert_eq!(pause(&app), Pause::Arranging);
}

/// The Debug page says each element under the title of its group, with the words its choices share.
#[test]
fn every_element_of_f3_is_chosen_on_its_page() {
    let (mut app, _) = app(Vec::new());
    press(&mut app, "options");
    press(&mut app, "tab:debug");
    let said = texts(&mut app);
    for words in ["Player", "Graphs", "Drawn in the world", "With F3", "Never"] {
        assert!(said.contains(&words.to_owned()), "{words}: {said:?}");
    }
    let fps = Entry::Fps.key();
    press(&mut app, &format!("{fps}:next"));
    let always = When::Always.to_value();
    assert_eq!(value(&app, fps), Some(always));
}

/// A preset changes every element, and the changes are undone as any other.
#[test]
fn a_preset_chooses_for_every_element_and_is_undone() {
    let (mut app, _) = app(Vec::new());
    let (fps, biome) = (Entry::Fps.key(), Entry::Biome.key());
    press(&mut app, "options");
    press(&mut app, "tab:debug");
    press(&mut app, &format!("{biome}:next"));
    let chosen = value(&app, biome);
    assert!(chosen.is_some());
    press(&mut app, "debug-performance");
    assert_eq!(value(&app, fps), Some(When::Always.to_value()));
    assert_eq!(value(&app, biome), None);
    press(&mut app, "debug-default");
    assert_eq!(value(&app, fps), None);
    press(&mut app, "undo-changes");
    assert_eq!((value(&app, fps), value(&app, biome)), (None, None));
}

fn search(app: &mut App, typed: &str) {
    let world = app.world_mut();
    let mut fields = world.query_filtered::<&mut EditableText, With<SearchField>>();
    let mut field = fields.single_mut(world).expect("one search");
    crate::ui::text_field::replace(&mut field, typed);
    for _ in 0..3 {
        app.update();
    }
}

/// Each word is looked for in the label, the explanation and the title of a setting; another page is whole.
#[test]
fn a_long_page_is_searched() {
    let (mut app, _) = app(Vec::new());
    press(&mut app, "options");
    press(&mut app, "tab:debug");
    search(&mut app, "BIOME");
    let of_biomes = |entry| matches!(entry, Entry::Biome | Entry::CaveBiome);
    assert_eq!(shown(&mut app), debug_rows(of_biomes));
    search(&mut app, "graphs");
    let graphs = |entry: Entry| entry.group() == Entry::FrameGraph.group();
    assert_eq!(shown(&mut app), debug_rows(graphs));
    search(&mut app, "nothing like it");
    assert_eq!(shown(&mut app), Vec::<String>::new());
    let nothing = "No setting has these words.".to_owned();
    assert!(texts(&mut app).contains(&nothing));
    search(&mut app, "");
    assert_eq!(shown(&mut app), debug_rows(|_| true));

    search(&mut app, "biome");
    press(&mut app, "tab:advanced");
    assert!(shown(&mut app).contains(&FOG_END.to_string()));
    search(&mut app, "fog");
    assert!(shown(&mut app).contains(&FOG_END.to_string()));
    assert!(!shown(&mut app).contains(&Entry::Fps.key().to_string()));
}

#[test]
fn the_pause_opens_it_and_escape_goes_back_one_level_at_a_time() {
    let mut app = in_game();
    tap(&mut app, KeyCode::Escape);
    assert_eq!(pause(&app), Pause::Paused);
    press(&mut app, "options");
    assert_eq!(pause(&app), Pause::Options);
    assert!(is_open(&app));
    tap(&mut app, KeyCode::Escape);
    assert_eq!(pause(&app), Pause::Paused, "never straight into the game");
    assert!(!is_open(&app));
    named(&mut app, "resume");
    tap(&mut app, KeyCode::Escape);
    assert_eq!(pause(&app), Pause::Running);

    // The game ends under the options: the screen goes with it.
    tap(&mut app, KeyCode::Escape);
    press(&mut app, "options");
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::Offline);
    app.update();
    assert!(!is_open(&app));
    assert!(shown(&mut app).is_empty());
}

#[test]
fn advanced_has_a_row_for_every_setting_and_each_page_its_own() {
    let (mut app, _) = advanced(Vec::new());
    let keys = |keep: &dyn Fn(&crate::fields::FieldMeta) -> bool| {
        let mut keys: Vec<String> = setting_fields()
            .iter()
            .filter(|meta| keep(meta))
            .map(|meta| meta.key.to_string())
            .collect();
        keys.sort();
        keys
    };
    assert_eq!(shown(&mut app), keys(&|_| true));
    // Round to the first level.
    press(&mut app, "level:next");
    assert_eq!(shown(&mut app), keys(&|meta| meta.level == Level::Player));
    press(&mut app, "tab:video");
    assert_eq!(shown(&mut app), keys(&|meta| meta.page == Page::Video));
    press(&mut app, "tab:audio");
    assert_eq!(shown(&mut app), keys(&|meta| meta.page == Page::Audio));
    press(&mut app, "tab:controls");
    assert_eq!(shown(&mut app), keys(&|meta| meta.page == Page::Controls));
    // The actions' buttons are under them.
    press(&mut app, "tab:pad");
    assert_eq!(shown(&mut app), keys(&|meta| meta.page == Page::Pad));
}

#[test]
fn a_switch_is_applied_saved_and_reset() {
    let (mut app, written) = advanced(Vec::new());
    let switch = widget::<crate::ui::switch::UiSwitch>(&mut app, FIRST_PERSON);
    let default = app
        .world()
        .resource::<SettingsStore>()
        .default_value(FIRST_PERSON)
        .unwrap();
    let other = FieldValue::Bool(default != FieldValue::Bool(true));
    app.world_mut().trigger(ToggleChecked { entity: switch });
    app.update();
    assert_eq!(value(&app, FIRST_PERSON), Some(other));
    assert_eq!(files(&mut app, &written).len(), 1);
    press(&mut app, "reset:orbit_camera.first_person");
    assert_eq!(value(&app, FIRST_PERSON), None);
}

/// Refused by the file's own rule or not a number: nothing changes, the row says why and shows
/// the setting's value again, the second time too.
#[test]
fn a_refused_value_says_why_and_the_row_shows_the_setting_again() {
    let (mut app, written) = advanced(Vec::new());
    let before = field_text(&mut app, FOG_END);
    for typed in ["99999", "abc", "abc"] {
        type_in(&mut app, FOG_END, typed);
        tap(&mut app, KeyCode::Enter);
        app.update();
        assert_eq!(field_text(&mut app, FOG_END), before, "{typed}");
        assert_eq!(value(&app, FOG_END), None);
    }
    let refusal = "\"abc\" is not a number".to_owned();
    assert!(texts(&mut app).contains(&refusal));
    assert!(files(&mut app, &written).is_empty());
    type_in(&mut app, FOG_END, "64,5");
    tap(&mut app, KeyCode::Enter);
    app.update();
    assert_eq!(value(&app, FOG_END), Some(FieldValue::Float(64.5)));
    assert!((app.world().resource::<FogSettings>().min_end - 64.5).abs() < f32::EPSILON);
    assert!(!texts(&mut app).contains(&refusal));
}

#[test]
fn escape_in_a_field_only_leaves_the_field() {
    let (mut app, _) = advanced(Vec::new());
    type_in(&mut app, FOG_END, "64");
    tap(&mut app, KeyCode::Escape);
    app.world_mut().resource_mut::<InputFocus>().clear();
    app.update();
    app.update();
    assert!(is_open(&app));
    assert_eq!(value(&app, FOG_END), None, "the edit is given up");
    tap(&mut app, KeyCode::Escape);
    assert!(!is_open(&app));
}

/// The question about the display is over the options: Escape gives it the safe answer, and the
/// options stay. Failed before: they closed under a question still asked.
#[test]
fn escape_answers_the_display_question_and_leaves_the_options_open() {
    let mode = SettingKey::new("video", "display_mode");
    let (mut app, _) = app(Vec::new());
    let before = app
        .world()
        .resource::<crate::video_options::VideoSettings>()
        .display_mode;
    press(&mut app, "options");
    let exclusive = FieldValue::Text("exclusive".to_owned());
    crate::settings::change_setting(
        app.world_mut(),
        mode,
        Some(exclusive),
        crate::settings::Save::Now,
    )
    .unwrap();
    app.update();
    named(&mut app, "revert-display");
    tap(&mut app, KeyCode::Escape);
    app.update();
    assert!(is_open(&app));
    let video = app
        .world()
        .resource::<crate::video_options::VideoSettings>();
    assert_eq!(video.display_mode, before);
    tap(&mut app, KeyCode::Escape);
    app.update();
    assert!(!is_open(&app), "answered: the next one leaves");
}

#[test]
fn a_value_still_typed_is_taken_when_the_page_or_the_screen_goes() {
    let (mut app, _) = advanced(Vec::new());
    type_in(&mut app, FOG_END, "64");
    press(&mut app, "tab:video");
    assert_eq!(value(&app, FOG_END), Some(FieldValue::Float(64.0)));
    press(&mut app, "tab:advanced");
    type_in(&mut app, FOG_END, "65");
    press(&mut app, "done");
    assert!(!is_open(&app));
    assert_eq!(value(&app, FOG_END), Some(FieldValue::Float(65.0)));
}

/// A drag applies at each move and is saved once, when released or when the screen goes.
#[test]
fn a_dragged_slider_applies_live_and_is_saved_once() {
    let (mut app, written) = app(Vec::new());
    press(&mut app, "options");
    for travel in [0.2, 0.3, 0.4] {
        slide(&mut app, FOG_START, travel, false);
    }
    assert!((app.world().resource::<FogSettings>().start_fraction - 0.4).abs() < 1e-6);
    assert!(texts(&mut app).contains(&"0.4".to_owned()));
    assert!(written.lock().unwrap().is_empty(), "not while dragged");
    slide(&mut app, FOG_START, 0.4, true);
    assert_eq!(files(&mut app, &written).len(), 1);

    slide(&mut app, FOG_START, 0.6, false);
    press(&mut app, "done");
    // The writer is idle and owes nothing: `flush` writes no other change left for later.
    let last = files(&mut app, &written);
    assert_eq!(last.len(), 2);
    assert!(last.last().unwrap().contains("start_fraction: 0.6"));
}

#[test]
fn a_choice_is_applied_shown_and_reset() {
    use crate::video_options::{DisplayMode, VideoSettings};
    let (mut app, _) = app(Vec::new());
    press(&mut app, "options");
    let mode = |app: &App| app.world().resource::<VideoSettings>().display_mode;
    press(&mut app, "video.display_mode:next");
    assert_eq!(mode(&app), DisplayMode::Fullscreen);
    assert!(texts(&mut app).contains(&"Fullscreen".to_owned()));
    press(&mut app, "reset:video.display_mode");
    assert_eq!(mode(&app), DisplayMode::Windowed);
    assert!(texts(&mut app).contains(&"Windowed".to_owned()));
}

/// ADR 0073: the language is chosen among the files found, each under its own name, and the screen
/// is made again in its words, with the row still under the player's hand.
#[test]
fn a_language_chosen_rewords_the_screen_at_once() {
    use crate::texts::{InterfaceSettings, texts_of};
    let language = SettingKey::new("interface", "language");
    let (mut app, _) = app(Vec::new());
    app.add_message::<crate::debug_options::DebugAction>();
    crate::texts::plugin(&mut app);
    let src = r#"(name: "Klingon", texts: {"mossholm.options.done": "Rin"})"#;
    app.insert_resource(texts_of("en", &[("mossholm", "xx.ron", src)]));
    press(&mut app, "options");
    press(&mut app, "tab:video");
    assert!(texts(&mut app).contains(&"English".to_owned()));
    slide(&mut app, FOG_START, 0.2, true);
    let row = widget::<crate::ui::cycler::UiCycler>(&mut app, language);
    focus_on(&mut app, row);

    tap(&mut app, KeyCode::ArrowRight);
    app.update();
    app.update();
    let chosen = app.world().resource::<InterfaceSettings>().language.clone();
    assert_eq!(String::from(chosen), "xx");
    let shown = texts(&mut app);
    assert!(shown.contains(&"Klingon".to_owned()) && shown.contains(&"Rin".to_owned()));
    assert!(!shown.contains(&"Done".to_owned()), "one screen, not two");
    assert!(
        shown.contains(&"Undo changes".to_owned()),
        "left out: English"
    );
    let row = widget::<crate::ui::cycler::UiCycler>(&mut app, language);
    assert_eq!(focused(&app), Some(row));

    press(&mut app, "undo-changes");
    app.update();
    app.update();
    assert_eq!(value(&app, language), None);
    assert_eq!(value(&app, FOG_START), None, "changed before the language");
    assert!(texts(&mut app).contains(&"Done".to_owned()));
}

/// Past five choices, a setting is a list that opens: it changes, rewords the screen and keeps the keyboard as the
/// arrows do.
#[test]
fn many_languages_are_chosen_in_a_list() {
    use crate::texts::{InterfaceSettings, texts_of};
    use crate::ui::choice::UiChoice;
    let language = SettingKey::new("interface", "language");
    let (mut app, _) = app(Vec::new());
    app.add_message::<crate::debug_options::DebugAction>();
    crate::texts::plugin(&mut app);
    let src = r#"(name: "Klingon", texts: {"mossholm.options.done": "Rin"})"#;
    let files =
        ["aa.ron", "bb.ron", "cc.ron", "dd.ron", "gg.ron"].map(|file| ("mossholm", file, src));
    app.insert_resource(texts_of("en", &files));
    press(&mut app, "options");
    press(&mut app, "tab:video");
    let button = |app: &mut App| {
        let choice = widget::<UiChoice>(app, language);
        choice::takes_keyboard(app.world(), choice)
    };
    let opener = button(&mut app);
    focus_on(&mut app, opener);
    tap(&mut app, KeyCode::Enter);
    assert_ne!(focused(&app), Some(opener), "in the list");
    tap(&mut app, KeyCode::End);
    assert_eq!(value(&app, language), None, "nothing chosen yet");
    tap(&mut app, KeyCode::Enter);
    app.update();
    app.update();
    let chosen = app.world().resource::<InterfaceSettings>().language.clone();
    assert_eq!(String::from(chosen), "gg");
    assert!(texts(&mut app).contains(&"Rin".to_owned()));
    let opener = button(&mut app);
    assert_eq!(focused(&app), Some(opener));
}

/// The server is asked for each view distance: a drag asks once, at its end.
#[test]
fn the_view_distance_changes_when_the_slider_is_released() {
    let (mut app, _) = app(Vec::new());
    press(&mut app, "options");
    let before = app.world().resource::<ViewDistance>().chunks();
    slide(&mut app, VIEW, 20.0, false);
    assert_eq!(app.world().resource::<ViewDistance>().chunks(), before);
    assert!(texts(&mut app).contains(&"20 chunks".to_owned()));
    slide(&mut app, VIEW, 20.0, true);
    assert_eq!(app.world().resource::<ViewDistance>().chunks(), 20);
}

/// Changed elsewhere (a debug chord) while the screen is open.
#[test]
fn a_row_follows_a_change_made_elsewhere() {
    let (mut app, _) = app(Vec::new());
    press(&mut app, "options");
    change_setting(app.world_mut(), VIEW, Some(FieldValue::Int(12)), Save::Now).unwrap();
    app.update();
    app.update();
    let slider = widget::<UiSlider>(&mut app, VIEW);
    assert_eq!(app.world().get::<SliderValue>(slider).unwrap().0, 12.0);
}

#[test]
fn undo_puts_back_what_the_file_said_when_the_screen_opened() {
    let (mut app, _) = app(Vec::new());
    change_setting(app.world_mut(), VIEW, Some(FieldValue::Int(12)), Save::Now).unwrap();
    press(&mut app, "options");
    let undo = named(&mut app, "undo-changes");
    assert!(app.world().get::<InteractionDisabled>(undo).is_some());
    slide(&mut app, VIEW, 20.0, true);
    slide(&mut app, VIEW, 25.0, true);
    slide(&mut app, FOG_START, 0.2, true);
    app.update();
    assert!(app.world().get::<InteractionDisabled>(undo).is_none());
    press(&mut app, "undo-changes");
    assert_eq!(value(&app, VIEW), Some(FieldValue::Int(12)));
    assert_eq!(value(&app, FOG_START), None, "the default, not written");
    assert_eq!(app.world().resource::<ViewDistance>().chunks(), 12);
    assert!(app.world().get::<InteractionDisabled>(undo).is_some());
}

#[test]
fn a_setting_the_environment_forces_is_shown_and_not_changed() {
    let forced = vec![(VIEW, "VOXEL_VIEW_DISTANCE", FieldValue::Int(5))];
    let (mut app, written) = app(forced);
    press(&mut app, "options");
    assert!(texts(&mut app).contains(&"set by VOXEL_VIEW_DISTANCE".to_owned()));
    assert!(texts(&mut app).contains(&"5 chunks".to_owned()));
    let slider = widget::<UiSlider>(&mut app, VIEW);
    assert!(app.world().get::<InteractionDisabled>(slider).is_some());
    let reset = named(&mut app, "reset:view_distance");
    assert!(app.world().get::<InteractionDisabled>(reset).is_some());
    assert!(files(&mut app, &written).is_empty());
}

/// Tab from the last widget of a page comes to Done, never to a widget of another page.
#[test]
fn tab_stops_only_on_what_is_shown() {
    let (mut app, _) = app(Vec::new());
    press(&mut app, "options");
    press(&mut app, "tab:controls");
    let mut stops = Vec::new();
    for _ in 0..30 {
        tap(&mut app, KeyCode::Tab);
        let stop = focused(&app).unwrap();
        assert!(app.world().get_entity(stop).is_ok());
        if stops.contains(&stop) {
            break;
        }
        stops.push(stop);
    }
    assert!(stops.contains(&named(&mut app, "done")));
    assert!(
        stops.contains(&named(&mut app, "tab:controls")),
        "the tab chosen"
    );
    // The strip, each row's widget and Reset, the two buttons.
    assert_eq!(stops.len(), 1 + 2 * shown(&mut app).len() + 2);
}

/// The sizes come from the screen; one kept from another screen stays shown.
#[test]
fn the_exclusive_sizes_are_the_screens() {
    use crate::video::screens::Screens;
    let (mut app, _) = app(Vec::new());
    app.insert_resource(Screens::showing(&[
        UVec2::new(1280, 720),
        UVec2::new(1920, 1080),
    ]));
    press(&mut app, "options");
    press(&mut app, "tab:video");
    assert!(texts(&mut app).contains(&"The screen's own".to_owned()));
    let size = SettingKey::new("video", "exclusive_size");
    let text = |text: &str| Some(FieldValue::Text(text.to_owned()));
    press(&mut app, "video.exclusive_size:next");
    assert_eq!(value(&app, size), text("1920x1080"), "the largest first");
    assert!(texts(&mut app).contains(&"1920 x 1080".to_owned()));
    change_setting(app.world_mut(), size, text("800x600"), Save::Now).unwrap();
    press(&mut app, "tab:controls");
    press(&mut app, "tab:video");
    assert!(texts(&mut app).contains(&"800 x 600".to_owned()));
}

/// Stage O-11: a drag asks the server once, at its end, and the row says what it granted.
#[test]
fn the_far_view_is_asked_on_release_and_the_servers_grant_is_said() {
    use crate::terrain::far::FarViewSettings;
    use crate::terrain::far::GrantedFarView;
    let far = SettingKey::new("far_view", "chunks");
    let (mut app, _) = app(Vec::new());
    press(&mut app, "options");
    press(&mut app, "tab:video");
    let asked = |app: &App| app.world().resource::<FarViewSettings>().requested();
    let before = asked(&app);
    for travel in [100.0, 90.0, 80.0] {
        slide(&mut app, far, travel, false);
        assert_eq!(asked(&app), before, "still dragged");
    }
    slide(&mut app, far, 80.0, true);
    assert_eq!(asked(&app), 80);
    let says = |app: &mut App, grant: Option<u8>| {
        app.insert_resource(GrantedFarView(grant));
        app.update();
        app.update();
        texts(app).contains(&"The server grants 64 chunks".to_owned())
    };
    assert!(!says(&mut app, None), "no answer yet");
    assert!(says(&mut app, Some(64)));
    assert!(!says(&mut app, Some(80)), "all that was asked");
    assert!(says(&mut app, Some(64)));
    slide(&mut app, far, 32.0, true);
    app.update();
    assert!(!says(&mut app, Some(32)));
}

/// The row says that the game sees less far than what it shows.
#[test]
fn a_view_distance_lowered_for_the_video_memory_is_said() {
    use crate::net::view_distance::ViewLimit;
    let (mut app, _) = app(Vec::new());
    press(&mut app, "options");
    press(&mut app, "tab:video");
    let says = |app: &mut App| {
        app.update();
        app.update();
        let found = texts(app);
        found.iter().any(|text| text.starts_with("Lowered to 5"))
    };
    app.insert_resource(ViewLimit::default());
    assert!(!says(&mut app));
    let mut limit = ViewLimit::default();
    limit.lower(ViewDistance::DEFAULT, 5, Duration::ZERO);
    app.insert_resource(limit);
    assert!(says(&mut app));
    app.insert_resource(ViewLimit::default());
    assert!(!says(&mut app));
}

/// As `game/menu` does it (stage O-12).
#[cfg(feature = "debug_remote")]
#[test]
fn a_row_is_set_by_its_settings_name() {
    let (mut app, _) = advanced(Vec::new());
    let set = |app: &mut App, name: &str, typed: &str| {
        let world = app.world_mut();
        let row = world
            .query::<(Entity, &super::SettingRow)>()
            .iter(world)
            .find(|(_, row)| row.name() == name)
            .unwrap()
            .0;
        super::SettingRow::set(world, row, typed);
        app.update();
        let row = app.world().get::<super::SettingRow>(row).unwrap();
        (row.value().unwrap(), row.error())
    };
    let fov = "video.fov_degrees";
    assert_eq!(set(&mut app, fov, "90"), ("90".to_owned(), None));
    let (kept, error) = set(&mut app, fov, "500");
    assert_eq!(kept, "90");
    assert!(error.is_some());
    let vsync = "video.vsync";
    assert_eq!(set(&mut app, vsync, "false"), ("false".to_owned(), None));
    assert!(set(&mut app, vsync, "maybe").1.is_some());
}

/// Stage O-13: a tab for the pack, its rows changed, saved and undone like any other.
#[test]
fn a_pack_has_its_tab_and_its_rows() {
    use crate::settings::packs::tests::{GLOW, STYLE, my_mod};
    let (mut app, written) = app_with(Vec::new(), my_mod());
    press(&mut app, "options");
    press(&mut app, "tab:mods.my_mod");
    assert_eq!(shown(&mut app), ["mods.my_mod.glow", "mods.my_mod.style"]);
    slide(&mut app, GLOW, 1.5, true);
    assert_eq!(value(&app, GLOW), Some(FieldValue::Float(1.5)));
    press(&mut app, "mods.my_mod.style:next");
    assert_eq!(
        value(&app, STYLE),
        Some(FieldValue::Text("round".to_owned()))
    );
    let saved = files(&mut app, &written).pop().unwrap();
    assert!(
        saved.contains("my_mod") && saved.contains("round"),
        "{saved}"
    );

    // Also on the page it asks for, with where it comes from, and on Advanced.
    press(&mut app, "tab:video");
    assert!(shown(&mut app).contains(&STYLE.to_string()));
    assert!(!shown(&mut app).contains(&GLOW.to_string()));
    assert!(texts(&mut app).contains(&"from My mod".to_owned()));
    press(&mut app, "tab:advanced");
    assert!(shown(&mut app).contains(&GLOW.to_string()));

    press(&mut app, "undo-changes");
    assert_eq!(value(&app, GLOW), None);
    assert_eq!(value(&app, STYLE), None);
}

/// The longest page scrolls between the tabs and the buttons, which stay on screen.
#[test]
fn the_buttons_stay_on_screen_under_the_longest_page() {
    let (mut app, _) = app(Vec::new());
    add_layout(&mut app, UVec2::new(1280, 720));
    press(&mut app, "options");
    press(&mut app, "tab:advanced");
    let (tab, done) = (named(&mut app, "tab:advanced"), named(&mut app, "done"));
    let (tab, done) = (bounds(&app, tab), bounds(&app, done));
    assert!(tab.min.y >= 0.0 && tab.max.y < done.min.y, "{tab:?}");
    assert!(done.max.y <= 720.0, "{done:?}");
}

/// The shipped options in every window, on the pages with the widest rows and the most of them, with the largest words
/// too: it is there that they are given up.
#[test]
fn everything_of_the_shipped_options_can_be_used() {
    use crate::ui::test_support::{
        WINDOWS, assert_reachable, show_in, wear_shipped, with_largest_words,
    };

    let (mut app, _) = app(Vec::new());
    wear_shipped(&mut app);
    add_layout(&mut app, UVec2::new(1280, 720));
    press(&mut app, "options");
    for page in ["tab:video", "tab:keys", "tab:debug", "tab:advanced"] {
        press(&mut app, page);
        for (factor, largest) in [(0.5, false), (1.0, false), (1.5, false), (1.0, true)] {
            with_largest_words(&mut app, largest);
            for size in WINDOWS {
                show_in(&mut app, size, factor);
                let case = format!("{page} in {size} at {factor}, {largest}");
                assert_reachable(&mut app, &case);
            }
        }
    }
}
