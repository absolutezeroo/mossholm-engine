//! The client settings: precedence, recovery of a faulty file, unknown fields, version,
//! environment overrides and the deprecated alias, the template, the disk side.

use std::time::Duration;

use game_content::config::parse_layer;

use super::layer::read_file;
use super::*;
use crate::toon::ToonPreset;

const PATH: &str = "client.ron";

fn env_of(vars: &[(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    let vars = vars.to_vec();
    move |name| {
        vars.iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| (*v).to_owned())
    }
}

fn no_env(_: &str) -> Option<String> {
    None
}

fn load(text: &str, env: EnvLookup<'_>) -> LoadedSettings {
    ClientSettings::load(&Sources {
        file: Some((PATH, text)),
        env,
    })
    .unwrap()
}

/// Whether one warning contains every part of `parts`.
fn warned(warnings: &[String], parts: &[&str]) -> bool {
    warnings
        .iter()
        .any(|warning| parts.iter().all(|part| warning.contains(part)))
}

#[test]
fn defaults_without_a_file_and_the_file_is_created() {
    let loaded = ClientSettings::load(&Sources {
        file: None,
        env: &no_env,
    })
    .unwrap();
    let settings = &loaded.settings;
    assert_eq!(settings.connect_addr.value, DEFAULT_CONNECT_ADDR);
    assert_eq!(settings.connect_addr.origin, ConfigOrigin::Default);
    assert_eq!(settings.view_distance.value, ViewDistance::DEFAULT);
    assert_eq!(settings.client_id, None);
    assert_eq!(settings.grass, GrassSettings::default());
    assert_eq!(settings.toon, ToonSettings::default());
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    // A missing file is written: the template.
    assert_eq!(loaded.rewrite, Some(ClientSettings::template().unwrap()));
}

/// The template reads back strictly (`deny_unknown_fields`) to "only the version set", and
/// leniently with no warning and nothing to rewrite.
#[test]
fn the_template_reads_back_to_the_defaults() {
    let text = ClientSettings::template().unwrap();
    let strict: ClientSettingsLayer = parse_layer(&text, PATH).unwrap();
    assert_eq!(
        strict,
        ClientSettingsLayer {
            version: Some(SETTINGS_VERSION),
            ..ClientSettingsLayer::default()
        }
    );
    let read = read_file(&text, PATH);
    assert!(read.warnings.is_empty(), "{:?}", read.warnings);
    assert!(!read.rewrite);
    // Every section is there, its defaults commented.
    for section in [
        "debug",
        "free_camera",
        "meshing",
        "grass",
        "toon",
        "fly",
        "remote",
    ] {
        assert!(
            text.contains(&format!("\n    {section}: (\n")),
            "{section}: {text}"
        );
    }
    assert!(text.contains("        // radius: 48.0,\n"), "{text}");
    assert!(text.contains("    // view_distance: 8,\n"), "{text}");
    assert!(text.contains("    // Range: 2 to 32.\n"), "{text}");
}

#[test]
fn precedence_is_default_file_env() {
    let file = "(version: 1, connect_addr: \"127.0.0.1:6000\", view_distance: 12)";
    let loaded = load(file, &no_env);
    assert!(loaded.rewrite.is_none());
    assert_eq!(loaded.settings.connect_addr.value.port(), 6000);
    assert_eq!(
        loaded.settings.connect_addr.origin,
        ConfigOrigin::file(PATH)
    );
    assert_eq!(loaded.settings.view_distance.value.chunks(), 12);

    let env = env_of(&[
        (env::CONNECT_ADDR, "192.168.1.20:7000"),
        (env::VIEW_DISTANCE, "4"),
        (env::CLIENT_ID, "42"),
    ]);
    let loaded = load(file, &env);
    assert_eq!(loaded.settings.connect_addr.value.port(), 7000);
    assert_eq!(
        loaded.settings.connect_addr.origin,
        ConfigOrigin::Env {
            name: env::CONNECT_ADDR
        }
    );
    assert_eq!(loaded.settings.view_distance.value.chunks(), 4);
    assert_eq!(loaded.settings.client_id.map(|id| id.value), Some(42));
    // An environment override is never written into the file.
    assert!(loaded.rewrite.is_none());
}

#[test]
fn the_deprecated_server_addr_still_works_with_a_warning() {
    let env = env_of(&[(env::SERVER_ADDR, "127.0.0.1:6001")]);
    let loaded = load("(version: 1)", &env);
    assert_eq!(loaded.settings.connect_addr.value.port(), 6001);
    assert!(warned(
        &loaded.warnings,
        &["VOXEL_SERVER_ADDR is deprecated"]
    ));

    let both = env_of(&[
        (env::SERVER_ADDR, "127.0.0.1:6001"),
        (env::CONNECT_ADDR, "127.0.0.1:6002"),
    ]);
    let loaded = load("(version: 1)", &both);
    assert_eq!(loaded.settings.connect_addr.value.port(), 6002);
    assert!(warned(&loaded.warnings, &["the old one is ignored"]));
}

/// A developer's variable is never silently reset: every invalid one is an error, listed.
#[test]
fn invalid_environment_variables_are_errors_all_at_once() {
    let env = env_of(&[
        (env::CONNECT_ADDR, "localhost"),
        (env::VIEW_DISTANCE, "99"),
        (env::CLIENT_ID, "-1"),
    ]);
    let errors = ClientSettings::load(&Sources {
        file: Some((PATH, "(version: 1)")),
        env: &env,
    })
    .unwrap_err();
    let text = errors.to_string();
    assert_eq!(errors.as_slice().len(), 3, "{text}");
    for name in [env::CONNECT_ADDR, env::VIEW_DISTANCE, env::CLIENT_ID] {
        assert!(text.contains(name), "{text}");
    }
}

const FAULTY: &str = "(
    version: 1,
    view_distance: 99,
    grass: (
        radius: \"far\",
        cards_per_block: 2,
    ),
    toon: (preset: \"neon\"),
)
";

/// Each faulty value is reset on its own, with a warning naming it and its position; the
/// valid ones are kept, and the rewritten file holds only them.
#[test]
fn a_faulty_value_is_reset_with_a_warning_and_the_file_rewritten() {
    let loaded = load(FAULTY, &no_env);
    let warnings = &loaded.warnings;
    assert!(
        warned(
            warnings,
            &["client.ron:3:5: view_distance: 99 is out of range"]
        ),
        "{warnings:?}"
    );
    assert!(
        warned(
            warnings,
            &["client.ron:5:9: grass.radius:", "reset to its default"]
        ),
        "{warnings:?}"
    );
    assert!(
        warned(
            warnings,
            &["client.ron:8:12: toon.preset:", "unknown preset \"neon\""]
        ),
        "{warnings:?}"
    );
    assert_eq!(warnings.len(), 3, "{warnings:?}");

    let settings = &loaded.settings;
    assert_eq!(settings.view_distance.value, ViewDistance::DEFAULT);
    assert_eq!(settings.view_distance.origin, ConfigOrigin::Default);
    assert_eq!(settings.grass.radius, GrassSettings::default().radius);
    assert_eq!(settings.grass.cards_per_block, 2);
    assert_eq!(settings.toon, ToonSettings::default());

    let rewritten = loaded.rewrite.unwrap();
    let read = read_file(&rewritten, PATH);
    assert!(read.warnings.is_empty(), "{:?}", read.warnings);
    assert!(!read.rewrite);
    assert_eq!(read.layer.grass.cards_per_block, Some(2));
    assert_eq!(read.layer.grass.radius, None);
    assert_eq!(read.layer.view_distance, None);
    assert_eq!(read.layer.toon.preset, None);
}

/// Unknown names are refused by the strict layer (with their position), dropped with a
/// warning by the lenient reading, and removed from the rewritten file.
#[test]
fn unknown_settings_are_removed_with_a_warning() {
    let text =
        "(\n    version: 1,\n    colour_blind: true,\n    grass: (wind: 1, enabled: false),\n)\n";
    let strict = parse_layer::<ClientSettingsLayer>(text, PATH).unwrap_err();
    assert!(strict.to_string().contains("colour_blind"), "{strict}");

    let loaded = load(text, &no_env);
    assert!(warned(
        &loaded.warnings,
        &["client.ron:3:5: colour_blind: unknown setting, removed"]
    ));
    assert!(warned(
        &loaded.warnings,
        &["client.ron:4:13: grass.wind: unknown setting, removed"]
    ));
    assert!(!loaded.settings.grass.enabled);
    let rewritten = loaded.rewrite.unwrap();
    assert!(!rewritten.contains("colour_blind"), "{rewritten}");
    assert!(
        rewritten.contains("        enabled: false,\n"),
        "{rewritten}"
    );
}

/// A file that does not parse at all: every setting at its default, the position of the
/// syntax error in the warning, and the file rewritten (the disk side keeps a `.bak`).
#[test]
fn a_syntax_error_resets_everything_with_its_position() {
    let loaded = load("(\n    view_distance: 12\n", &no_env);
    assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
    let warning = &loaded.warnings[0];
    // `client.ron:<line>:<column>: ...`
    let position = warning.strip_prefix("client.ron:");
    assert!(
        position.is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit())),
        "{warning}"
    );
    assert!(warning.contains("every client setting"), "{warning}");
    assert_eq!(loaded.settings.view_distance.value, ViewDistance::DEFAULT);
    assert_eq!(loaded.rewrite, Some(ClientSettings::template().unwrap()));
}

#[test]
fn version_missing_or_invalid_is_repaired() {
    let loaded = load("(view_distance: 12)", &no_env);
    assert!(warned(&loaded.warnings, &["version: missing"]));
    assert_eq!(loaded.settings.view_distance.value.chunks(), 12);
    assert!(loaded.rewrite.unwrap().contains("    version: 1,\n"));

    let loaded = load("(version: 0, view_distance: 12)", &no_env);
    assert!(warned(
        &loaded.warnings,
        &["client.ron:1:2: version: 0 is out of range"]
    ));
    assert!(loaded.rewrite.is_some());
}

/// A file from a newer game: what this version knows is used, the rest ignored, and the
/// file is never rewritten (it would lose the newer settings).
#[test]
fn a_newer_version_is_read_but_never_rewritten() {
    let text = "(version: 2, view_distance: 12, future_setting: 3, view_distance_typo: 1)";
    let loaded = load(text, &no_env);
    assert!(warned(&loaded.warnings, &["newer game (version 2"]));
    assert!(warned(
        &loaded.warnings,
        &["future_setting: unknown setting, ignored"]
    ));
    assert_eq!(loaded.settings.view_distance.value.chunks(), 12);
    assert!(loaded.rewrite.is_none());
}

#[test]
fn sections_override_their_resources() {
    let text = "(
        version: 1,
        debug: (graph_history: 120, gpu_timings: true),
        free_camera: (walk_speed: 20.0),
        meshing: (view_bonus: 0.25, max_uploads_per_frame: 64),
        grass: (enabled: false, radius: 32),
        toon: (preset: \"cel_hard\", outlines: false),
        fly: (double_tap_window_ms: 400),
        remote: (port: 16000),
    )";
    let loaded = load(text, &no_env);
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    assert!(loaded.rewrite.is_none());
    let settings = loaded.settings;
    assert_eq!(settings.debug.graph_history, 120);
    assert!(settings.debug.gpu_timings);
    assert_eq!(settings.free_camera.walk_speed, 20.0);
    assert_eq!(
        settings.free_camera.run_speed,
        FreeCameraSettings::default().run_speed
    );
    assert_eq!(settings.meshing.view_bonus, 0.25);
    assert_eq!(settings.meshing.max_uploads_per_frame, 64);
    assert!(!settings.grass.enabled);
    // An integer where a float is expected is accepted.
    assert_eq!(settings.grass.radius, 32.0);
    let mut cel_hard = ToonPreset::CelHard.settings();
    cel_hard.outline.enabled = false;
    assert_eq!(settings.toon, cel_hard);
    assert_eq!(settings.fly.double_tap_window, Duration::from_millis(400));
    assert_eq!(settings.remote.port, 16000);
}

#[test]
fn explicit_some_and_none_are_accepted() {
    let loaded = load(
        "(version: 1, view_distance: Some(12), grass: (radius: None))",
        &no_env,
    );
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    assert_eq!(loaded.settings.view_distance.value.chunks(), 12);
    assert_eq!(
        loaded.settings.grass.radius,
        GrassSettings::default().radius
    );
}

/// The resources are inserted before the plugins, whose `init_resource` keeps them.
#[test]
fn insert_into_puts_the_resources_before_the_plugins() {
    let mut settings = ClientSettings::from_env(&no_env).unwrap();
    settings.grass.radius = 12.0;
    settings.view_distance.value = ViewDistance::new(5).unwrap();
    let mut app = App::new();
    settings.insert_into(&mut app);
    app.init_resource::<GrassSettings>();
    assert_eq!(app.world().resource::<GrassSettings>().radius, 12.0);
    assert_eq!(app.world().resource::<ViewDistance>().chunks(), 5);
    assert!(app.world().contains_resource::<MeshingSettings>());
    assert!(app.world().contains_resource::<FlyControls>());
}

/// A fresh folder under the system temp folder, removed first.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("game_client_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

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

    // Faulty: repaired, the previous file kept as `.bak`.
    std::fs::write(&path, FAULTY).unwrap();
    let loaded = load_standalone(&lookup).unwrap();
    assert!(warned(&loaded.report.warnings, &["rewritten", ".bak"]));
    assert_eq!(loaded.settings.grass.cards_per_block, 2);
    let backup = std::fs::read_to_string(path.with_file_name("client.ron.bak")).unwrap();
    assert_eq!(backup, FAULTY);
    let repaired = std::fs::read_to_string(&path).unwrap();
    assert!(
        repaired.contains("        cards_per_block: 2,\n"),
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

/// Single player joins its server in memory: the connection variables mean nothing there,
/// so an invalid one does not stop it.
#[test]
fn single_player_ignores_the_connection_variables() {
    let dir = temp_dir("settings_integrated");
    let path = dir.join(FILE_NAME).display().to_string();
    let lookup = move |name: &str| match name {
        env::CLIENT_CONFIG => Some(path.clone()),
        env::CONNECT_ADDR | env::SERVER_ADDR | env::CLIENT_ID => Some("invalid".to_owned()),
        _ => None,
    };
    assert!(load_standalone(&lookup).is_err());
    let loaded = load_integrated(&lookup);
    std::fs::remove_dir_all(&dir).unwrap();
    let loaded = loaded.unwrap();
    assert_eq!(loaded.settings.connect_addr.value, DEFAULT_CONNECT_ADDR);
    assert!(
        loaded.report.warnings.is_empty(),
        "{:?}",
        loaded.report.warnings
    );
}
