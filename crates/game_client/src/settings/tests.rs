//! The client settings: precedence, recovery of a faulty file, unknown fields, version,
//! environment overrides and the deprecated alias, the template, the disk side.

use std::time::Duration;

use game_content::config::parse_layer;

use super::layer::read_file;
use super::*;
use crate::character::AnimationSettings;
use crate::debug::DebugSettings;
use crate::debug::free_camera::FreeCameraSettings;
use crate::debug::remote_settings::RemoteSettings;
use crate::net::connection::ConnectionSettings;
use crate::player::camera::OrbitCameraSettings;
use crate::player::control::FlyControls;
use crate::shading::fog::FogSettings;
use crate::terrain::meshing::MeshingSettings;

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
        "fly",
        "orbit_camera",
        "animation",
        "fog",
        "far_view",
        "connection",
        "remote",
    ] {
        assert!(
            text.contains(&format!("\n    {section}: (\n")),
            "{section}: {text}"
        );
    }
    assert!(
        text.contains("        // graph_font_size: 12.0,\n"),
        "{text}"
    );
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
    debug: (
        graph_font_size: \"far\",
        chunk_border_radius: 2,
    ),
    fog: (start_fraction: \"half\"),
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
            &[
                "client.ron:5:9: debug.graph_font_size:",
                "reset to its default"
            ]
        ),
        "{warnings:?}"
    );
    assert!(
        warned(
            warnings,
            &[
                "client.ron:8:11: fog.start_fraction:",
                "reset to its default"
            ]
        ),
        "{warnings:?}"
    );
    assert_eq!(warnings.len(), 3, "{warnings:?}");

    let settings = &loaded.settings;
    assert_eq!(settings.view_distance.value, ViewDistance::DEFAULT);
    assert_eq!(settings.view_distance.origin, ConfigOrigin::Default);
    assert_eq!(
        settings.sections.debug.graph_font_size,
        DebugSettings::default().graph_font_size
    );
    assert_eq!(settings.sections.debug.chunk_border_radius, 2);
    assert_eq!(settings.sections.fog, FogSettings::default());

    let rewritten = loaded.rewrite.unwrap();
    let read = read_file(&rewritten, PATH);
    assert!(read.warnings.is_empty(), "{:?}", read.warnings);
    assert!(!read.rewrite);
    assert_eq!(read.layer.debug.chunk_border_radius, Some(2));
    assert_eq!(read.layer.debug.graph_font_size, None);
    assert_eq!(read.layer.view_distance, None);
    assert_eq!(read.layer.fog.start_fraction, None);
}

/// Unknown names are refused by the strict layer (with their position), dropped with a
/// warning by the lenient reading, and removed from the rewritten file.
#[test]
fn unknown_settings_are_removed_with_a_warning() {
    let text = "(\n    version: 1,\n    colour_blind: true,\n    debug: (wind: 1, gpu_timings: false),\n)\n";
    let strict = parse_layer::<ClientSettingsLayer>(text, PATH).unwrap_err();
    assert!(strict.to_string().contains("colour_blind"), "{strict}");

    let loaded = load(text, &no_env);
    assert!(warned(
        &loaded.warnings,
        &["client.ron:3:5: colour_blind: unknown setting, removed"]
    ));
    assert!(warned(
        &loaded.warnings,
        &["client.ron:4:13: debug.wind: unknown setting, removed"]
    ));
    assert!(!loaded.settings.sections.debug.gpu_timings);
    let rewritten = loaded.rewrite.unwrap();
    assert!(!rewritten.contains("colour_blind"), "{rewritten}");
    assert!(
        rewritten.contains("        gpu_timings: false,\n"),
        "{rewritten}"
    );
}

/// ADR 0044 (2026-12-21): the toon look and the scene's lights left the base game; the
/// `toon` and `lighting` sections an older game wrote are unknown settings, removed with a
/// warning, and the rest of the file is kept.
#[test]
fn the_toon_and_lighting_sections_of_older_files_are_removed() {
    let text = "(\n    version: 1,\n    toon: (outlines: false),\n    lighting: (sun_illuminance: 10000),\n    fog: (start_fraction: 0.6),\n)\n";
    let loaded = load(text, &no_env);
    for warning in [
        "client.ron:3:5: toon: unknown setting, removed",
        "client.ron:4:5: lighting: unknown setting, removed",
    ] {
        assert!(
            warned(&loaded.warnings, &[warning]),
            "{:?}",
            loaded.warnings
        );
    }
    assert_eq!(loaded.warnings.len(), 2, "{:?}", loaded.warnings);
    assert_eq!(loaded.settings.sections.fog.start_fraction, 0.6);
    let rewritten = loaded.rewrite.unwrap();
    assert!(!rewritten.contains("outlines"), "{rewritten}");
    assert!(!rewritten.contains("sun_illuminance"), "{rewritten}");
    assert!(rewritten.contains("start_fraction: 0.6"), "{rewritten}");
}

/// A file that does not parse at all: every setting at its default, the position of the
/// syntax error in the warning, and the file rewritten (the disk side keeps the faulty one).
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
        debug: (graph_history: 120, gpu_timings: true, graph_font_size: 32),
        free_camera: (walk_speed: 20.0),
        meshing: (view_bonus: 0.25, max_uploads_per_frame: 64),
        fly: (double_tap_window_ms: 400),
        orbit_camera: (zoom_max: 30.0),
        animation: (fade_ms: 150),
        fog: (start_fraction: 0.6),
        connection: (max_retry_ms: 30000),
        remote: (port: 16000),
    )";
    let loaded = load(text, &no_env);
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    assert!(loaded.rewrite.is_none());
    let settings = loaded.settings;
    assert_eq!(settings.sections.debug.graph_history, 120);
    assert!(settings.sections.debug.gpu_timings);
    assert_eq!(settings.sections.free_camera.walk_speed, 20.0);
    assert_eq!(
        settings.sections.free_camera.run_speed,
        FreeCameraSettings::default().run_speed
    );
    assert_eq!(settings.sections.meshing.view_bonus, 0.25);
    assert_eq!(settings.sections.meshing.max_uploads_per_frame, 64);
    // An integer where a float is expected is accepted.
    assert_eq!(settings.sections.debug.graph_font_size, 32.0);
    assert_eq!(
        settings.sections.fly.double_tap_window,
        Duration::from_millis(400)
    );
    assert_eq!(settings.sections.orbit_camera.zoom_max, 30.0);
    assert_eq!(
        settings.sections.orbit_camera.zoom_min,
        OrbitCameraSettings::default().zoom_min
    );
    assert_eq!(settings.sections.animation.fade_ms, 150);
    assert_eq!(settings.sections.fog.start_fraction, 0.6);
    assert_eq!(settings.sections.connection.max_retry_ms, 30_000);
    assert_eq!(settings.sections.remote.port, 16000);
    // The start-up log lists what the file set.
    let summary = settings.to_string();
    for line in [
        "debug.graph_font_size = 32.0 (file)",
        "fly.double_tap_window_ms = 400 (file)",
        "connection.max_retry_ms = 30000 (file)",
        "remote.port = 16000 (file)",
    ] {
        assert!(summary.contains(line), "{line}: {summary}");
    }
    assert!(!summary.contains("walk_speed = 30"), "{summary}");
}

#[test]
fn explicit_some_and_none_are_accepted() {
    let loaded = load(
        "(version: 1, view_distance: Some(12), debug: (graph_font_size: None))",
        &no_env,
    );
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    assert_eq!(loaded.settings.view_distance.value.chunks(), 12);
    assert_eq!(
        loaded.settings.sections.debug.graph_font_size,
        DebugSettings::default().graph_font_size
    );
}

/// The resources are inserted before the plugins, whose `init_resource` keeps them.
#[test]
fn insert_into_puts_the_resources_before_the_plugins() {
    let mut settings = ClientSettings::from_env(&no_env).unwrap();
    settings.sections.debug.graph_font_size = 12.0;
    settings.view_distance.value = ViewDistance::new(5).unwrap();
    let mut app = App::new();
    settings.insert_into(&mut app);
    app.init_resource::<DebugSettings>();
    assert_eq!(
        app.world().resource::<DebugSettings>().graph_font_size,
        12.0
    );
    assert_eq!(app.world().resource::<ViewDistance>().chunks(), 5);
    assert!(app.world().contains_resource::<MeshingSettings>());
    assert!(app.world().contains_resource::<FlyControls>());
    assert!(app.world().contains_resource::<OrbitCameraSettings>());
    assert!(app.world().contains_resource::<AnimationSettings>());
    assert!(app.world().contains_resource::<FogSettings>());
    assert!(app.world().contains_resource::<ConnectionSettings>());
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

/// A Windows editor may save with a byte order mark: it must not reset every setting.
#[test]
fn a_byte_order_mark_is_ignored() {
    let loaded = load("\u{feff}(version: 1, view_distance: 12)", &no_env);
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    assert!(loaded.rewrite.is_none());
    assert_eq!(loaded.settings.view_distance.value.chunks(), 12);
}

/// `version: Some(2)` is a newer file like `version: 2`: never reset and rewritten.
#[test]
fn a_newer_version_written_as_some_is_still_newer() {
    let loaded = load("(version: Some(2), view_distance: 12)", &no_env);
    assert!(warned(&loaded.warnings, &["newer game (version 2"]));
    assert!(loaded.rewrite.is_none());
    assert_eq!(loaded.settings.view_distance.value.chunks(), 12);
}

#[test]
fn a_section_written_as_some_is_read() {
    let loaded = load(
        "(version: 1, debug: Some((graph_font_size: 20.0)), fly: None)",
        &no_env,
    );
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    assert_eq!(loaded.settings.sections.debug.graph_font_size, 20.0);
    assert_eq!(loaded.settings.sections.fly, FlyControls::default());
}

#[test]
fn content_dir_precedence_is_default_file_env() {
    let loaded = load("(version: 1)", &no_env);
    assert_eq!(loaded.settings.content_dir.value, default_content_dir());
    assert_eq!(loaded.settings.content_dir.origin, ConfigOrigin::Default);

    let file = "(version: 1, content_dir: \"from_file\")";
    let loaded = load(file, &no_env);
    assert_eq!(
        loaded.settings.content_dir.value,
        PathBuf::from("from_file")
    );
    assert_eq!(loaded.settings.content_dir.origin, ConfigOrigin::file(PATH));

    let loaded = load(file, &env_of(&[(env::CONTENT_DIR, "from_env")]));
    assert_eq!(loaded.settings.content_dir.value, PathBuf::from("from_env"));
    assert_eq!(
        loaded.settings.content_dir.origin,
        ConfigOrigin::Env {
            name: env::CONTENT_DIR
        }
    );
}

/// Failed before: the default was the folder of the machine that compiled the game, so a built
/// one did not start anywhere else. (The order and the refusal: `game_content`'s `content_dir`.)
#[test]
fn the_content_is_looked_for_beside_the_executable_too() {
    let beside = std::env::current_exe().unwrap().with_file_name("content");
    let nowhere = Sourced::new(beside.clone(), ConfigOrigin::Default);
    let error = crate::content::default_content_dirs()
        .check(&nowhere, |_| false)
        .unwrap_err()
        .to_string();
    let first = error.find(&format!("- {}", beside.display()));
    let repository = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let second = error.find(&format!("- {}", repository.display()));
    assert!(first.is_some() && first < second, "{error}");
}

/// The faulty file values are reset and the file repaired, while a valid environment
/// override still wins (and is never written into the file).
#[test]
fn a_faulty_file_with_a_valid_environment_override() {
    let loaded = load(FAULTY, &env_of(&[(env::VIEW_DISTANCE, "4")]));
    assert!(warned(
        &loaded.warnings,
        &["view_distance: 99 is out of range"]
    ));
    assert_eq!(loaded.settings.view_distance.value.chunks(), 4);
    assert_eq!(
        loaded.settings.view_distance.origin,
        ConfigOrigin::Env {
            name: env::VIEW_DISTANCE
        }
    );
    let rewritten = read_file(&loaded.rewrite.unwrap(), PATH);
    assert_eq!(rewritten.layer.view_distance, None);
    assert_eq!(rewritten.layer.debug.chunk_border_radius, Some(2));
}

/// An empty path variable (also what a non-Unicode value reads as) is an error naming it,
/// never the path "".
#[test]
fn an_empty_path_variable_is_an_error() {
    let errors = ClientSettings::from_env(&env_of(&[(env::CONTENT_DIR, "")])).unwrap_err();
    assert!(errors.to_string().contains(env::CONTENT_DIR), "{errors}");

    let lookup = env_of(&[(env::CLIENT_CONFIG, ""), (env::CONNECT_ADDR, "nowhere")]);
    assert!(settings_path(&lookup).is_err());
    // Every environment error at once.
    let error = format!("{:#}", load_standalone(&lookup).unwrap_err());
    assert!(error.contains(env::CLIENT_CONFIG), "{error}");
    assert!(error.contains(env::CONNECT_ADDR), "{error}");
}

/// A stale invalid deprecated alias does not stop a client that sets the new name.
#[test]
fn the_deprecated_alias_is_not_parsed_when_the_new_name_is_set() {
    let env = env_of(&[
        (env::CONNECT_ADDR, "127.0.0.1:6002"),
        (env::SERVER_ADDR, "not an address"),
    ]);
    let loaded = load("(version: 1)", &env);
    assert_eq!(loaded.settings.connect_addr.value.port(), 6002);
    assert!(warned(&loaded.warnings, &["the old one is ignored"]));
}

/// Every commented default of `template`, uncommented (doc comments stay), and how many.
pub(super) fn uncomment_defaults(template: &str) -> (String, usize) {
    let is_entry = |text: &str| {
        text.ends_with(',')
            && text.split_once(": ").is_some_and(|(name, _)| {
                !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '_')
            })
    };
    let mut count = 0;
    let mut text = String::new();
    for line in template.lines() {
        let entry = line.trim_start();
        let indent = &line[..line.len() - entry.len()];
        match entry.strip_prefix("// ") {
            Some(entry) if indent.len() >= 4 && is_entry(entry) => {
                count += 1;
                text.push_str(&format!("{indent}{entry}\n"));
            }
            _ => text.push_str(&format!("{line}\n")),
        }
    }
    (text, count)
}

/// The template with every default uncommented reads back to the defaults with no warning,
/// and sets every field (`game_content/AGENTS.md`: every field present).
#[test]
fn the_template_uncommented_reads_back_to_the_defaults_with_every_field() {
    let (text, uncommented) = uncomment_defaults(&ClientSettings::template().unwrap());
    assert!(uncommented > 0);
    let loaded = load(&text, &no_env);
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    assert!(loaded.rewrite.is_none());
    let settings = &loaded.settings;
    assert_eq!(settings.connect_addr.value, DEFAULT_CONNECT_ADDR);
    assert_eq!(settings.connect_addr.origin, ConfigOrigin::file(PATH));
    assert_eq!(settings.view_distance.value, ViewDistance::DEFAULT);
    assert_eq!(settings.sections.debug, DebugSettings::default());
    assert_eq!(settings.sections.free_camera, FreeCameraSettings::default());
    assert_eq!(settings.sections.meshing, MeshingSettings::default());
    assert_eq!(settings.sections.fly, FlyControls::default());
    assert_eq!(
        settings.sections.orbit_camera,
        OrbitCameraSettings::default()
    );
    assert_eq!(settings.sections.animation, AnimationSettings::default());
    assert_eq!(settings.sections.fog, FogSettings::default());
    assert_eq!(settings.sections.connection, ConnectionSettings::default());
    assert_eq!(settings.sections.remote, RemoteSettings::default());
    // Every field was set: written back, no commented default is left.
    let strict: ClientSettingsLayer = parse_layer(&text, PATH).unwrap();
    let rewritten = layer::write_file(&strict).unwrap();
    assert_eq!(uncomment_defaults(&rewritten).1, 0, "{rewritten}");
}

/// Points `VOXEL_CLIENT_CONFIG` at `path`.
fn config_at(path: &std::path::Path) -> impl Fn(&str) -> Option<String> {
    let path = path.display().to_string();
    move |name| (name == env::CLIENT_CONFIG).then(|| path.clone())
}

/// What the first title shows of the settings a start-up loaded.
fn told_on_the_title(settings: ClientSettings) -> Option<String> {
    let mut app = App::new();
    settings.insert_into(&mut app);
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

/// Starts a game on `path` as the binaries do, changes the view distance as the debug chords
/// do, exits, and returns what the file then holds.
fn play_and_change_the_view(path: &std::path::Path, env: EnvLookup<'_>) -> String {
    let loaded = load_standalone(env).unwrap();
    let mut app = App::new();
    loaded.settings.insert_into(&mut app);
    app.add_plugins(super::plugin);
    app.update();
    *app.world_mut().resource_mut::<ViewDistance>() = ViewDistance::from_clamped(20);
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
