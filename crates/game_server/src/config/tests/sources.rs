//! Which source wins, the deprecated names, and what a file or a variable may not say.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use game_content::config::{ConfigOrigin, DefaultContentDirs, Sourced};
use game_content::pack::OnDeath;

use super::{PATH, addr, config, errors, load, lookup};
use crate::config::*;
use crate::world::{DEFAULT_WORLD_NAME, DEFAULT_WORLDS_DIR};

/// A world chosen in the menu opens with its own seed: a configured seed is dropped, or it
/// would refuse every world made with another.
#[test]
fn a_chosen_world_drops_a_configured_seed() {
    let mut config = load(Some("(seed: 99)"), &[]).unwrap().config;
    config.choose_world("viking-bay".to_owned());
    assert_eq!(config.world_name.value, "viking-bay");
    assert_eq!(config.seed.origin, ConfigOrigin::Default);
    // Its cheats too: a chosen world opens with its own.
    let mut config = load(Some("(allow_cheats: true)"), &[]).unwrap().config;
    config.choose_world("viking-bay".to_owned());
    assert_eq!(config.allow_cheats.origin, ConfigOrigin::Default);
}

/// `game_pack` (ADR 0039) is read from the file only, empty by default (the only
/// game pack), checked as a pack id, never written in the template, and dropped for a chosen
/// world (it opens with its own game).
#[test]
fn game_pack_is_a_file_setting_dropped_for_a_chosen_world() {
    let unset = load(Some("()"), &[]).unwrap().config;
    assert_eq!(unset.requested_game_pack(), None);
    let mut set = load(Some(r#"(game_pack: "stone_age")"#), &[])
        .unwrap()
        .config;
    assert_eq!(set.requested_game_pack(), Some("stone_age"));
    assert_eq!(set.game_pack.origin, ConfigOrigin::file(PATH));
    set.choose_world("viking-bay".to_owned());
    assert_eq!(set.requested_game_pack(), None);
    let errors = load(Some(r#"(game_pack: "Stone Age")"#), &[]).unwrap_err();
    assert!(errors.to_string().contains("game_pack"), "{errors}");
    let template = ServerConfig::template().unwrap();
    assert!(!template.contains("\n    game_pack:"), "{template}");
    assert!(template.contains("game_pack: \"id\""), "{template}");
}

/// `packs` (ADR 0072) is read from the file only; an empty list is a request for none, no list
/// is no request; ids are checked; described in the template, never written in it; dropped for a
/// chosen world (it plays with its own).
#[test]
fn packs_is_a_file_setting_dropped_for_a_chosen_world() {
    let unset = load(Some("()"), &[]).unwrap().config;
    assert_eq!(unset.requested_packs(), None);
    let none = load(Some("(packs: [])"), &[]).unwrap().config;
    assert_eq!(none.requested_packs(), Some(&BTreeSet::new()));
    let mut set = load(Some(r#"(packs: ["lamps", "bridges", "lamps"])"#), &[])
        .unwrap()
        .config;
    let wanted = BTreeSet::from(["bridges".to_owned(), "lamps".to_owned()]);
    assert_eq!(set.requested_packs(), Some(&wanted));
    assert_eq!(set.packs.origin, ConfigOrigin::file(PATH));
    assert!(
        set.to_string().contains("packs = [bridges, lamps]"),
        "{set}"
    );
    set.choose_world("viking-bay".to_owned());
    assert_eq!(set.requested_packs(), None);
    let errors = load(Some(r#"(packs: ["lamps", "../lamps"])"#), &[]).unwrap_err();
    assert!(errors.to_string().contains("`../lamps`"), "{errors}");
    let template = ServerConfig::template().unwrap();
    assert!(!template.contains("\n    packs:"), "{template}");
    assert!(template.contains("packs: [\"id\", \"id\"]"), "{template}");
}

/// `allow_cheats` is read from the file only, defaults to `false`, and is never
/// written in the template (a written one would be a request every world must match).
#[test]
fn allow_cheats_is_read_from_the_file_only_and_not_written_in_the_template() {
    let unset = load(Some("()"), &[]).unwrap().config;
    assert!(!unset.allow_cheats.value);
    assert_eq!(unset.allow_cheats.origin, ConfigOrigin::Default);
    let set = load(Some("(allow_cheats: true)"), &[]).unwrap().config;
    assert!(set.allow_cheats.value);
    assert_eq!(set.allow_cheats.origin, ConfigOrigin::file(PATH));
    let template = ServerConfig::template().unwrap();
    assert!(!template.contains("\n    allow_cheats:"), "{template}");
    assert!(template.contains("allow_cheats: true (default: false)"));
    // `on_death`, likewise: unset, it is the game pack's.
    assert_eq!(unset.on_death.value, None);
    let mut set = load(Some("(on_death: Keep)"), &[]).unwrap().config;
    assert_eq!(
        (set.on_death.value, &set.on_death.origin),
        (Some(OnDeath::Keep), &ConfigOrigin::file(PATH))
    );
    assert!(!template.contains("\n    on_death:"), "{template}");
    set.choose_world("viking-bay".to_owned());
    assert_eq!(set.on_death.value, None);
    // `mode` too: a world has its own.
    assert_eq!(unset.mode.value, None);
    let mut set = load(Some("(mode: \"builder\")"), &[]).unwrap().config;
    assert_eq!(set.mode.value.as_deref(), Some("builder"));
    assert!(!template.contains("\n    mode:"), "{template}");
    set.choose_world("viking-bay".to_owned());
    assert_eq!(set.mode.value, None);
}

#[test]
fn allow_flight_is_read_from_the_file_only() {
    let config = config(Some("(allow_flight: true)"), &[]);
    assert_eq!(config.allow_flight.origin, ConfigOrigin::file(PATH));
    let flight = config.default_role_flight();
    assert!(flight.fly, "the default role holds mossholm.fly");
    assert_eq!(flight.max_fly_speed, crate::roles::DEFAULT_MAX_FLY_SPEED);
    // A non-boolean is a parse error at its position, never a silent "no".
    let found = errors(Some("(allow_flight: 1)"), &[]);
    assert_eq!(found, [(String::new(), format!("{PATH}:1:15"))]);
}

#[test]
fn environment_overrides_the_file() {
    let file = "(seed: 1, spawn_pregen_radius: 2, bind_addr: \"127.0.0.2:6000\", edit_burst: 3)";
    let config = config(Some(file), &[(env::SEED, "5")]);
    assert_eq!(config.seed.value, 5);
    assert_eq!(config.seed.origin, ConfigOrigin::Env { name: env::SEED });
    assert_eq!(config.spawn_pregen_radius.value, 2);
    assert_eq!(config.spawn_pregen_radius.origin, ConfigOrigin::file(PATH));
    assert_eq!(config.bind_addr.value, addr("127.0.0.2:6000"));
    assert_eq!(config.edit_limits().burst, 3);
    // Not in the file: the default.
    assert_eq!(config.max_players.origin, ConfigOrigin::Default);
}

#[test]
fn world_name_and_folder_from_each_source() {
    let defaults = config(None, &[]);
    assert_eq!(defaults.world_name.value, DEFAULT_WORLD_NAME);
    assert_eq!(defaults.worlds_dir.value, Path::new(DEFAULT_WORLDS_DIR));
    let file = "(world_name: \"from_file\", worlds_dir: \"saves/worlds\")";
    let from_file = config(Some(file), &[]);
    assert_eq!(from_file.world_name.value, "from_file");
    assert_eq!(from_file.worlds_dir.value, Path::new("saves/worlds"));
    let from_env = config(
        Some(file),
        &[(env::WORLD, "from-env"), (env::WORLDS_DIR, "/srv/worlds")],
    );
    assert_eq!(from_env.world_name.value, "from-env");
    assert_eq!(
        from_env.world_name.origin,
        ConfigOrigin::Env { name: env::WORLD }
    );
    assert_eq!(from_env.worlds_dir.value, Path::new("/srv/worlds"));
}

#[test]
fn invalid_world_names_and_an_empty_folder_are_refused() {
    let too_long = "a".repeat(33);
    for name in ["", "My World", "../up", "con", too_long.as_str()] {
        let found = errors(None, &[(env::WORLD, name)]);
        assert_eq!(
            found,
            [("world_name".to_owned(), "env VOXEL_WORLD".to_owned())],
            "{name:?}"
        );
    }
    assert_eq!(
        errors(Some("(worlds_dir: \"\")"), &[]),
        [("worlds_dir".to_owned(), PATH.to_owned())]
    );
}

#[test]
fn the_caller_default_worlds_folder_never_beats_a_set_one() {
    let mut solo = config(None, &[]);
    solo.default_worlds_dir(PathBuf::from("user/data/worlds"));
    assert_eq!(solo.worlds_dir.value, Path::new("user/data/worlds"));
    assert_eq!(solo.worlds_dir.origin, ConfigOrigin::Default);
    let mut set = config(None, &[(env::WORLDS_DIR, "mine")]);
    set.default_worlds_dir(PathBuf::from("user/data/worlds"));
    assert_eq!(set.worlds_dir.value, Path::new("mine"));
}

#[test]
fn unknown_key_is_refused_with_its_position() {
    // The netcode key in particular: a secret never goes in the file.
    let file = "(\n    version: 1,\n    netcode_key: \"00\",\n)";
    let errors = load(Some(file), &[]).unwrap_err();
    let [error] = errors.as_slice() else {
        panic!("expected one error: {errors}");
    };
    assert!(error.message.contains("netcode_key"), "{error}");
    assert!(error.to_string().starts_with("server.ron:3:"), "{error}");
}

#[test]
fn every_error_is_reported_at_once() {
    let file = "(streaming_radius: 99, max_players: 0, log_filter: \"info,[[\")";
    let found = errors(Some(file), &[(env::SEED, "abc"), (env::ALLOW_LAN, "true")]);
    let fields: Vec<_> = found.iter().map(|(field, _)| field.as_str()).collect();
    assert_eq!(
        fields,
        [
            "allow_lan",
            "seed",
            "max_players",
            "streaming_radius",
            "log_filter"
        ],
        "{found:?}"
    );
    assert_eq!(found[1].1, "env VOXEL_SEED");
    assert_eq!(found[2].1, PATH);
}

#[test]
fn another_file_version_is_refused() {
    assert_eq!(
        errors(Some("(version: 2)"), &[]),
        [("version".to_owned(), PATH.to_owned())]
    );
}

#[test]
fn deprecated_address_variable_is_read_with_a_warning() {
    let loaded = load(None, &[(env::SERVER_ADDR, "127.0.0.3:5000")]).unwrap();
    assert_eq!(loaded.config.bind_addr.value, addr("127.0.0.3:5000"));
    assert_eq!(
        loaded.config.bind_addr.origin,
        ConfigOrigin::Env {
            name: env::SERVER_ADDR
        }
    );
    let [warning] = loaded.warnings.as_slice() else {
        panic!("expected one warning: {:?}", loaded.warnings);
    };
    assert!(
        warning.contains("deprecated") && warning.contains(env::BIND_ADDR),
        "{warning}"
    );

    // Both set: the new name wins, the warning says the old one is ignored.
    let loaded = load(
        None,
        &[
            (env::SERVER_ADDR, "127.0.0.3:5000"),
            (env::BIND_ADDR, "127.0.0.4:5000"),
        ],
    )
    .unwrap();
    assert_eq!(loaded.config.bind_addr.value, addr("127.0.0.4:5000"));
    assert!(
        loaded.warnings[0].contains("ignored"),
        "{:?}",
        loaded.warnings
    );
    assert!(load(None, &[]).unwrap().warnings.is_empty());
}

/// `world_radius` (file) and `VOXEL_WORLD_RADIUS` were the finite world's radius before step
/// S3: an old `server.ron` still loads, the value now sizes the spawn area, with a warning;
/// the new names win.
#[test]
fn deprecated_world_radius_is_read_as_the_spawn_area_with_a_warning() {
    let loaded = load(Some("(world_radius: 4)"), &[]).unwrap();
    assert_eq!(loaded.config.spawn_pregen_radius.value, 4);
    assert_eq!(
        loaded.config.spawn_pregen_radius.origin,
        ConfigOrigin::file(PATH)
    );
    let [warning] = loaded.warnings.as_slice() else {
        panic!("expected one warning: {:?}", loaded.warnings);
    };
    assert!(
        warning.contains("world_radius is deprecated") && warning.contains("spawn_pregen_radius"),
        "{warning}"
    );

    let loaded = load(
        Some("(world_radius: 4, spawn_pregen_radius: 1)"),
        &[(env::WORLD_RADIUS, "2")],
    )
    .unwrap();
    // The variable overrides the file; its old name still counts.
    assert_eq!(loaded.config.spawn_pregen_radius.value, 2);
    assert_eq!(loaded.warnings.len(), 2, "{:?}", loaded.warnings);
    assert!(
        loaded.warnings[0].contains("ignored"),
        "{:?}",
        loaded.warnings
    );
    assert!(loaded.warnings[1].contains(env::SPAWN_PREGEN_RADIUS));

    let loaded = load(
        Some("(world_radius: 4)"),
        &[(env::WORLD_RADIUS, "2"), (env::SPAWN_PREGEN_RADIUS, "0")],
    )
    .unwrap();
    assert_eq!(loaded.config.spawn_pregen_radius.value, 0);
    assert_eq!(
        loaded.config.spawn_pregen_radius.origin,
        ConfigOrigin::Env {
            name: env::SPAWN_PREGEN_RADIUS
        }
    );
    assert!(
        loaded.warnings[1].contains("ignored"),
        "{:?}",
        loaded.warnings
    );
    // An old radius above the new ceiling is an error, not a silent clamp, naming the key
    // actually written.
    let errors = load(Some("(world_radius: 16)"), &[]).unwrap_err();
    assert!(errors.to_string().contains("never raise it"), "{errors}");
    assert!(errors.to_string().contains("world_radius"), "{errors}");
    let errors = load(None, &[(env::WORLD_RADIUS, "16")]).unwrap_err();
    assert!(errors.to_string().contains("world_radius"), "{errors}");
    let errors = load(Some("(spawn_pregen_radius: 16)"), &[]).unwrap_err();
    assert!(!errors.to_string().contains("world_radius"), "{errors}");
}

#[test]
fn solo_ignores_the_client_meaning_of_the_old_address_variable() {
    let vars = [(env::SERVER_ADDR, "192.168.1.10:5000")];
    let loaded = load_integrated(&lookup(&vars)).unwrap();
    assert_eq!(loaded.config.bind_addr.value, DEFAULT_BIND_ADDR);
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    // The dedicated server reads it, and refuses this LAN address without the flag.
    assert!(load(None, &vars).is_err());
}

/// Failed before: the default was the folder of the machine that compiled the server, so a built
/// one did not start anywhere else. (The order and the refusal: `game_content`'s `content_dir`.)
#[test]
fn the_content_is_looked_for_beside_the_executable_too() {
    let beside = std::env::current_exe().unwrap().with_file_name("content");
    let nowhere = Sourced::new(beside.clone(), ConfigOrigin::Default);
    let error = disk::default_content_dirs()
        .check(&nowhere, |_| false)
        .unwrap_err()
        .to_string();
    let first = error.find(&format!("- {}", beside.display()));
    let second = error.find(&format!("- {}", DefaultContentDirs::SOURCES));
    assert!(first.is_some() && first < second, "{error}");
}

#[test]
fn a_named_config_file_must_exist() {
    let vars = [(env::SERVER_CONFIG, "does/not/exist/server.ron")];
    // One at a time: two configurations are too much for one array of the stack.
    let refused = |result: anyhow::Result<LoadedConfig>| {
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains("does/not/exist/server.ron"), "{error}");
    };
    refused(load_dedicated(&lookup(&vars)));
    refused(load_integrated(&lookup(&vars)));
    assert!(!Path::new("does/not/exist/server.ron").exists());
}
