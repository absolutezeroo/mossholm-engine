//! The settings file on the disk: created, repaired with a backup, never replaced when it cannot be
//! read or is newer, and what the title says of it.

use super::{FAULTY, temp_dir, warned};
use crate::settings::*;

#[test]
fn the_disk_side_creates_then_repairs_the_file_keeping_a_backup() {
    let dir = temp_dir("settings_disk");
    let path = dir.join("nested").join(FILE_NAME);
    let path_text = path.display().to_string();
    let lookup = move |name: &str| (name == env::CLIENT_CONFIG).then(|| path_text.clone());

    // Missing: created from the defaults, in a folder that did not exist.
    let loaded = load_standalone(&lookup).unwrap();
    assert!(warned(
        &loaded.report.notes,
        &["wrote the default settings"]
    ));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        ClientSettings::template().unwrap()
    );

    // Faulty: repaired, the player's own file kept as `.faulty`.
    std::fs::write(&path, FAULTY).unwrap();
    let loaded = load_standalone(&lookup).unwrap();
    assert!(warned(&loaded.report.warnings, &["rewritten", ".faulty"]));
    assert_eq!(loaded.settings.sections.debug.chunk_border_radius, 2);
    let kept = std::fs::read_to_string(path.with_file_name("client.ron.faulty")).unwrap();
    assert_eq!(kept, FAULTY);
    let repaired = std::fs::read_to_string(&path).unwrap();
    assert!(
        repaired.contains("        chunk_border_radius: 2,\n"),
        "{repaired}"
    );

    // Valid: read, never rewritten.
    let loaded = load_standalone(&lookup).unwrap();
    assert!(
        loaded.report.warnings.is_empty(),
        "{:?}",
        loaded.report.warnings
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), repaired);
    // No temporary file left behind.
    let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(names.len(), 2, "{names:?}");
}

/// Points `VOXEL_CLIENT_CONFIG` at `path`.
fn config_at(path: &std::path::Path) -> impl Fn(&str) -> Option<String> {
    let path = path.display().to_string();
    move |name| (name == env::CLIENT_CONFIG).then(|| path.clone())
}

/// What the first title shows of the settings a start-up loaded.
fn told_on_the_title(settings: ClientSettings) -> Option<String> {
    let mut app = App::new();
    if let Some(notice) = &settings.notice {
        crate::session::tell_at_start(&mut app, notice);
    }
    app.world()
        .get_resource::<crate::MenuNotice>()
        .map(|notice| notice.0.clone())
}

/// Failed before: a comma forgotten put every setting back to its default with one line in the
/// log, and the player's file, kept as `.bak`, was gone after the first change of the next
/// session. The title says it, and the file keeps its bytes under a name nothing else writes.
#[test]
fn a_syntax_error_is_told_and_the_file_is_kept_for_good() {
    let dir = temp_dir("settings_syntax");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(FILE_NAME);
    let env = config_at(&path);
    let good = "(version: 1, view_distance: 9)";
    std::fs::write(dir.join("client.ron.bak"), good).unwrap();
    let broken = "\u{feff}(\n    view_distance: 12\n";
    std::fs::write(&path, broken).unwrap();
    let loaded = load_standalone(&env).unwrap();
    let written = std::fs::read_to_string(&path).unwrap();
    let backup = std::fs::read_to_string(dir.join("client.ron.bak")).unwrap();
    // Two more sessions, each changing a setting.
    play_and_change_the_view(&path, &env);
    let next = load_standalone(&env).unwrap();
    std::fs::write(&path, good).unwrap();
    play_and_change_the_view(&path, &env);
    let kept = std::fs::read_to_string(dir.join("client.ron.faulty"));
    std::fs::remove_dir_all(&dir).unwrap();

    assert!(warned(&loaded.report.warnings, &["rewritten"]));
    assert_eq!(written, ClientSettings::template().unwrap());
    assert_eq!(backup, good, "the last good file is not replaced");
    assert_eq!(kept.unwrap(), broken);
    let told = told_on_the_title(loaded.settings).unwrap();
    for part in ["back to their default", "line ", "client.ron.faulty"] {
        assert!(told.contains(part), "{told}");
    }
    assert_eq!(told_on_the_title(next.settings), None, "told once");
}

/// A faulty value is told by its name; what an update removed, or a version not written, costs
/// the player nothing and is not.
#[test]
fn the_title_names_the_settings_back_to_their_default() {
    let dir = temp_dir("settings_told");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(FILE_NAME);
    let told = |text: &str| {
        std::fs::write(&path, text).unwrap();
        told_on_the_title(load_standalone(&config_at(&path)).unwrap().settings)
    };
    let faulty = told(FAULTY);
    let older = told("(view_distance: 12, toon: (outlines: false))");
    let not_text = {
        std::fs::write(&path, [0xff, 0xfe, 0x28, 0x00]).unwrap();
        told_on_the_title(load_standalone(&config_at(&path)).unwrap().settings)
    };
    let left = std::fs::read(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let faulty = faulty.unwrap();
    for name in [
        "view_distance",
        "debug.graph_font_size",
        "fog.start_fraction",
    ] {
        assert!(faulty.contains(name), "{faulty}");
    }
    assert!(faulty.contains("client.ron.faulty"), "{faulty}");
    assert_eq!(older, None);
    // Never replaced: its bytes could not be read.
    let not_text = not_text.unwrap();
    assert!(not_text.contains("cannot be read"), "{not_text}");
    assert!(not_text.contains("left as it is"), "{not_text}");
    assert_eq!(left, [0xff, 0xfe, 0x28, 0x00]);
}

/// A file from a newer game keeps its bytes: no rewrite, no backup.
#[test]
fn a_newer_version_on_disk_keeps_its_bytes() {
    let dir = temp_dir("settings_newer");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(FILE_NAME);
    let newer = "(version: 2, view_distance: 12, future_setting: (a: 1))\n";
    std::fs::write(&path, newer).unwrap();
    let loaded = load_standalone(&config_at(&path)).unwrap();
    let kept = std::fs::read_to_string(&path);
    let backup = dir.join("client.ron.bak").exists();
    let faulty = dir.join("client.ron.faulty").exists();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(loaded.settings.view_distance.value.chunks(), 12);
    assert_eq!(kept.unwrap(), newer);
    assert!(!backup && !faulty);
}

/// An unreadable path (here a folder) is never replaced: defaults, one warning.
#[test]
fn an_unreadable_path_is_never_replaced() {
    let dir = temp_dir("settings_unreadable");
    let path = dir.join(FILE_NAME);
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("inside.txt"), "kept").unwrap();
    let loaded = load_standalone(&config_at(&path)).unwrap();
    let still_a_folder = path.is_dir();
    let inside = std::fs::read_to_string(path.join("inside.txt"));
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(warned(
        &loaded.report.warnings,
        &["cannot read", "left unchanged"]
    ));
    assert!(still_a_folder);
    assert_eq!(inside.unwrap(), "kept");
}

#[expect(
    clippy::permissions_set_readonly_false,
    reason = "test cleanup of a file this test made read-only"
)]
fn make_writable(path: &std::path::Path) {
    let mut permissions = std::fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(false);
    std::fs::set_permissions(path, permissions).unwrap();
}

/// A read-only file is the player's choice: the corrected settings are used, the file is
/// left as it is, with one warning.
#[test]
fn a_read_only_file_is_respected() {
    let dir = temp_dir("settings_read_only");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(FILE_NAME);
    std::fs::write(&path, FAULTY).unwrap();
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions).unwrap();
    let loaded = load_standalone(&config_at(&path)).unwrap();
    let kept = std::fs::read_to_string(&path);
    let backup = dir.join("client.ron.faulty").exists();
    make_writable(&path);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(warned(&loaded.report.warnings, &["read-only"]));
    assert!(!warned(&loaded.report.warnings, &["rewritten"]));
    assert_eq!(kept.unwrap(), FAULTY);
    assert!(!backup);
    assert_eq!(loaded.settings.sections.debug.chunk_border_radius, 2);
}

/// Starts a game on `path` as the binaries do, changes the view distance as the options
/// do, exits, and returns what the file then holds.
fn play_and_change_the_view(path: &std::path::Path, env: EnvLookup<'_>) -> String {
    let loaded = load_standalone(env).unwrap();
    let mut app = App::new();
    loaded.settings.insert_into(&mut app);
    app.add_plugins(crate::settings::plugin);
    app.update();
    let key = SettingKey::new("", "view_distance");
    // Refused where the environment forces it.
    let _ = change_setting(app.world_mut(), key, Some(FieldValue::Int(20)), Save::Now);
    app.world_mut().write_message(AppExit::Success);
    app.update();
    std::fs::read_to_string(path).unwrap()
}

/// From the start-up to the last frame: a change in game is saved, but never into a newer
/// game's file, a read-only one, or over a value the environment forces.
#[test]
fn what_the_start_up_found_guards_the_file_in_game() {
    let dir = temp_dir("settings_guards");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(FILE_NAME);
    let backup = dir.join("client.ron.bak");
    let plain = config_at(&path);
    let valid = "(version: 1, view_distance: 12)";

    std::fs::write(&path, valid).unwrap();
    let text = play_and_change_the_view(&path, &plain);
    assert!(text.contains("    view_distance: 20,"), "{text}");
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), valid);

    // Repaired at start-up: the last good file is kept, replaced by neither the faulty one nor the
    // repaired one.
    std::fs::write(&path, FAULTY).unwrap();
    let text = play_and_change_the_view(&path, &plain);
    assert!(text.contains("    view_distance: 20,"), "{text}");
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), valid);
    let faulty = dir.join("client.ron.faulty");
    assert_eq!(std::fs::read_to_string(&faulty).unwrap(), FAULTY);

    let newer = "(version: 2, view_distance: 12, future_setting: (a: 1))";
    std::fs::write(&path, newer).unwrap();
    assert_eq!(play_and_change_the_view(&path, &plain), newer);

    std::fs::write(&path, valid).unwrap();
    let forced = |name: &str| {
        if name == env::VIEW_DISTANCE {
            Some("8".to_owned())
        } else {
            plain(name)
        }
    };
    assert_eq!(play_and_change_the_view(&path, &forced), valid);

    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions).unwrap();
    let kept = play_and_change_the_view(&path, &plain);
    make_writable(&path);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(kept, valid);
}
