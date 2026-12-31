//! Where a setting comes from: its default, the file, the environment and the deprecated alias,
//! the template, and the resources they end in.

use std::time::Duration;

use game_content::config::{DefaultContentDirs, parse_layer};

use super::{PATH, env_of, load, no_env, temp_dir, uncomment_defaults, warned};
use crate::character::AnimationSettings;
use crate::debug_options::DebugSettings;
use crate::debug_options::free_camera::FreeCameraSettings;
use crate::debug_options::remote_settings::RemoteSettings;
use crate::net::connection::ConnectionSettings;
use crate::net::players::smoothing::OtherPlayersSettings;
use crate::player::camera::OrbitCameraSettings;
use crate::player::control::FlyControls;
use crate::settings::layer::read_file;
use crate::settings::*;
use crate::shading::fog::FogSettings;
use crate::terrain::meshing::MeshingSettings;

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
        "other_players",
        "animation",
        "fog",
        "sky",
        "particles",
        "lying",
        "creatures",
        "statuses",
        "displays",
        "sounds",
        "subtitles",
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
        fog: (start_fraction: 0.7),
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
    assert_eq!(settings.sections.fog.start_fraction, 0.7);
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
    assert!(app.world().contains_resource::<OtherPlayersSettings>());
    assert!(app.world().contains_resource::<AnimationSettings>());
    assert!(app.world().contains_resource::<FogSettings>());
    assert!(app.world().contains_resource::<ConnectionSettings>());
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
    let second = error.find(&format!("- {}", DefaultContentDirs::SOURCES));
    assert!(first.is_some() && first < second, "{error}");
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
    assert_eq!(
        settings.sections.other_players,
        OtherPlayersSettings::default()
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
