//! A faulty file read as far as it holds: each fault reset with a warning, what an older or a
//! newer version wrote, a file that does not parse.

use game_content::config::parse_layer;

use super::{FAULTY, PATH, env_of, load, no_env, warned};
use crate::debug_options::DebugSettings;
use crate::player::control::FlyControls;
use crate::settings::layer::read_file;
use crate::settings::*;
use crate::shading::fog::FogSettings;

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
    let text = "(\n    version: 1,\n    toon: (outlines: false),\n    lighting: (sun_illuminance: 10000),\n    fog: (start_fraction: 0.7),\n)\n";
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
    assert_eq!(loaded.settings.sections.fog.start_fraction, 0.7);
    let rewritten = loaded.rewrite.unwrap();
    // As settings: the words may be in the comments of others.
    for gone in ["toon:", "outlines:", "lighting:", "sun_illuminance:"] {
        assert!(!rewritten.contains(gone), "{gone} {rewritten}");
    }
    assert!(rewritten.contains("start_fraction: 0.7"), "{rewritten}");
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
