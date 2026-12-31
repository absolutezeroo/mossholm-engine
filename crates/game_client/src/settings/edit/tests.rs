use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::super::disk::write_file_atomically;
use super::super::store::{self, Forced, StoreInfo};
use super::*;
use crate::debug_options::DebugSettings;
use crate::shading::fog::FogSettings;
use crate::video_options::view_distance::ViewDistance;

const VIEW: SettingKey = SettingKey::new("", "view_distance");
const FOG_START: SettingKey = SettingKey::new("fog", "start_fraction");

fn temp_file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("game_client_edit_{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.join("client.ron")
}

fn app(path: &Path, forced: Vec<Forced>) -> App {
    let mut app = App::new();
    app.init_resource::<ViewDistance>()
        .init_resource::<FogSettings>()
        .init_resource::<DebugSettings>()
        .insert_resource(SettingsStore::new(
            StoreInfo {
                path: path.to_owned(),
                read_only: None,
                exists: false,
                repaired: false,
            },
            ClientSettingsLayer::default(),
            forced,
            Arc::new(write_file_atomically),
        ))
        .add_plugins(store::plugin);
    app.update();
    app
}

/// Saves written once the writer is idle.
fn saved(app: &mut App) -> u64 {
    app.update();
    let mut store = app.world_mut().resource_mut::<SettingsStore>();
    assert!(store.flush(Duration::from_secs(5)));
    store.status().saved
}

fn change(app: &mut App, key: SettingKey, value: FieldValue) -> Result<(), SettingError> {
    change_setting(app.world_mut(), key, Some(value), Save::Now)
}

/// A change reaches the running game and the file; a reset brings the default back in both.
#[test]
fn a_change_is_applied_and_saved_then_reset() {
    let path = temp_file("applied");
    let mut app = app(&path, Vec::new());
    change(&mut app, FOG_START, FieldValue::Float(0.25)).unwrap();
    assert_eq!(app.world().resource::<FogSettings>().start_fraction, 0.25);
    assert_eq!(saved(&mut app), 1);
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("        start_fraction: 0.25,"), "{text}");

    change_setting(app.world_mut(), FOG_START, None, Save::Now).unwrap();
    assert_eq!(
        *app.world().resource::<FogSettings>(),
        FogSettings::default()
    );
    assert_eq!(saved(&mut app), 2);
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("        // start_fraction: "), "{text}");
}

/// Resetting the view distance leaves it unset: the system that saves the debug chords'
/// changes does not write the default back as the player's choice.
#[test]
fn the_view_distance_reset_stays_unset() {
    let path = temp_file("view");
    let mut app = app(&path, Vec::new());
    change(&mut app, VIEW, FieldValue::Int(20)).unwrap();
    assert_eq!(app.world().resource::<ViewDistance>().chunks(), 20);
    assert_eq!(
        saved(&mut app),
        1,
        "saved once, not again by the chords' system"
    );
    change_setting(app.world_mut(), VIEW, None, Save::Now).unwrap();
    assert_eq!(saved(&mut app), 2);
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("    // view_distance: 8,"), "{text}");
}

/// A change that must be confirmed is applied and shown, but no save holds it, the one at exit
/// included, until it is confirmed; changed back, there is nothing to confirm nor to write.
#[test]
fn a_change_to_confirm_stays_out_of_the_file_until_then() {
    let path = temp_file("confirmed");
    let mut app = app(&path, Vec::new());
    let mode = SettingKey::new("video", "display_mode");
    let text = |value: &str| FieldValue::Text(value.to_owned());
    let store = |app: &App| {
        let store = app.world().resource::<SettingsStore>();
        store.own_value(mode)
    };
    change(&mut app, mode, text("exclusive")).unwrap();
    assert_eq!(store(&app), Some(text("exclusive")));
    assert_eq!(saved(&mut app), 0);
    change_setting(app.world_mut(), mode, None, Save::Now).unwrap();
    app.world_mut().resource_mut::<SettingsStore>().confirm();
    assert_eq!(saved(&mut app), 0, "back to what the file says");

    change(&mut app, mode, text("exclusive")).unwrap();
    app.world_mut().write_message(AppExit::Success);
    app.update();
    assert_eq!(saved(&mut app), 0);
    assert!(!path.exists());

    app.world_mut().resource_mut::<SettingsStore>().confirm();
    assert_eq!(saved(&mut app), 1);
    let file = fs::read_to_string(&path).unwrap();
    assert!(file.contains("display_mode: \"exclusive\","), "{file}");

    // The default, written or left out: the same display, nothing to confirm.
    change(&mut app, mode, text("windowed")).unwrap();
    app.world_mut().resource_mut::<SettingsStore>().confirm();
    assert_eq!(saved(&mut app), 2);
    change_setting(app.world_mut(), mode, None, Save::Now).unwrap();
    assert_eq!(saved(&mut app), 3);
}

/// A dragged slider is applied at each step and written once, by the change that ends the
/// drag even when it brings no new value.
#[test]
fn a_drag_is_applied_live_and_saved_once() {
    let path = temp_file("drag");
    let mut app = app(&path, Vec::new());
    for chunks in [10, 11, 12] {
        let value = Some(FieldValue::Int(chunks));
        change_setting(app.world_mut(), VIEW, value, Save::Later).unwrap();
        app.update();
        assert_eq!(
            i64::from(app.world().resource::<ViewDistance>().chunks()),
            chunks
        );
    }
    assert!(!path.exists(), "nothing written while dragging");
    change(&mut app, VIEW, FieldValue::Int(12)).unwrap();
    assert_eq!(saved(&mut app), 1);
    // The same value again writes nothing.
    change(&mut app, VIEW, FieldValue::Int(12)).unwrap();
    assert_eq!(saved(&mut app), 1);
}

/// A drag cut by the game's exit is saved.
#[test]
fn a_drag_the_exit_interrupts_is_saved() {
    let path = temp_file("interrupted");
    let mut app = app(&path, Vec::new());
    let value = Some(FieldValue::Int(12));
    change_setting(app.world_mut(), VIEW, value, Save::Later).unwrap();
    app.world_mut().write_message(AppExit::Success);
    app.update();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("    view_distance: 12,"), "{text}");
}

/// A setting read at start-up is saved, and the running game keeps the value it started with.
#[test]
fn a_restart_setting_leaves_the_running_game_alone() {
    let path = temp_file("restart");
    let mut app = app(&path, Vec::new());
    let key = SettingKey::new("debug", "graph_history");
    change(&mut app, key, FieldValue::Int(1000)).unwrap();
    assert_eq!(
        *app.world().resource::<DebugSettings>(),
        DebugSettings::default()
    );
    let store = app.world().resource::<SettingsStore>();
    assert_eq!(store.value(key), Some(FieldValue::Int(1000)));
    assert_eq!(saved(&mut app), 1);
}

/// A refused change says why, and nothing is applied nor written.
#[test]
fn a_refused_change_changes_nothing() {
    let path = temp_file("refused");
    let forced = Forced {
        key: VIEW,
        variable: "VOXEL_VIEW_DISTANCE",
        value: FieldValue::Int(8),
    };
    let mut app = app(&path, vec![forced]);
    assert_eq!(
        change(&mut app, VIEW, FieldValue::Int(20)),
        Err(SettingError::Forced {
            key: VIEW,
            variable: "VOXEL_VIEW_DISTANCE"
        })
    );
    assert!(matches!(
        change(&mut app, FOG_START, FieldValue::Float(2.0)),
        Err(SettingError::Refused { .. })
    ));
    let unknown = SettingKey::new("fog", "colour");
    assert_eq!(
        change(&mut app, unknown, FieldValue::Int(1)),
        Err(SettingError::Unknown(unknown))
    );
    assert_eq!(app.world().resource::<ViewDistance>().chunks(), 8);
    assert_eq!(
        *app.world().resource::<FogSettings>(),
        FogSettings::default()
    );
    assert_eq!(saved(&mut app), 0);
    assert!(!path.exists());

    let mut without_file = World::new();
    assert_eq!(
        change_setting(&mut without_file, VIEW, None, Save::Now),
        Err(SettingError::NoStore)
    );
}
