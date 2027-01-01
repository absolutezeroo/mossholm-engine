//! The packs' settings in the store and in `client.ron`.

use std::time::Duration;

use super::*;
use crate::content::default_content_dir;
use crate::settings::layer::{read_file, write_file};
use crate::settings::{ClientSettingsLayer, Save, SettingError, SettingsStore, store_for_tests};

const SETTINGS: &str = r#"(settings: [
    (name: "glow",
     kind: Decimal(min: 0.0, max: 2.0, default: 1.0, step: 0.5)),
    (name: "style", page: Video,
     kind: Choice(options: ["plain", "round"], default: "plain")),
])"#;

const ACTIONS: &str = r#"(actions: [
    (name: "map", keys: ["KeyM"]),
    (name: "wave", keys: ["KeyW", "KeyH"]),
])"#;

/// What the pack `my_mod` adds.
pub(crate) fn my_mod() -> PackOptions {
    options(SETTINGS, ACTIONS).unwrap()
}

fn options(settings: &str, actions: &str) -> Result<PackOptions, Vec<ContentError>> {
    let manifest =
        game_content::pack::parse_manifest(r#"(id: "my_mod", version: "1.0.0", api_version: 1)"#)
            .unwrap();
    let mut options = PackOptions::default();
    options
        .add(
            &manifest,
            game_content::client_options::load_client_settings("s", settings).unwrap(),
            game_content::client_options::load_client_actions("a", actions).unwrap(),
        )
        .map(|()| options)
}

pub(crate) const GLOW: SettingKey = SettingKey::new("mods.my_mod", "glow");
pub(crate) const STYLE: SettingKey = SettingKey::new("mods.my_mod", "style");

fn text(text: &str) -> FieldValue {
    FieldValue::Text(text.to_owned())
}

/// A store over the file `text`, with the settings of `packs`.
fn store(text: &str, packs: PackOptions) -> (SettingsStore, crate::settings::WrittenFiles) {
    let read = read_file(text, "client.ron");
    assert_eq!(read.warnings, Vec::<String>::new());
    let (mut store, written) = store_for_tests(Vec::new());
    store.set_layer(read.layer);
    store.declare(packs.settings);
    (store, written)
}

const FILE: &str = r#"(version: 1, mods: {
    "my_mod": {"glow": 2, "style": "round"},
    "gone": {"size": 3, "name": "kept", "on": true, "part": 0.35},
})"#;

#[test]
fn a_packs_setting_is_read_changed_and_refused_like_the_games() {
    let (mut store, _) = store(FILE, my_mod());
    assert_eq!(store.value(GLOW), Some(FieldValue::Float(2.0)));
    assert_eq!(store.default_value(GLOW), Some(FieldValue::Float(1.0)));
    assert_eq!(store.value(STYLE), Some(text("round")));
    let change = store.change(GLOW, Some(FieldValue::Float(3.0)), Save::Later);
    assert!(matches!(change, Err(SettingError::Refused { .. })));
    assert_eq!(store.value(GLOW), Some(FieldValue::Float(2.0)));
    store.change(GLOW, None, Save::Later).unwrap();
    assert_eq!(store.own_value(GLOW), None);
    assert_eq!(store.value(GLOW), Some(FieldValue::Float(1.0)));
    let unknown = SettingKey::new("mods.my_mod", "nothing");
    let change = store.change(unknown, Some(FieldValue::Int(1)), Save::Later);
    assert!(matches!(change, Err(SettingError::Unknown(_))));
}

/// The rule the player counts on: a pack that is not there loses none of its values, even
/// when the file is written again.
#[test]
fn the_values_of_a_pack_that_is_gone_are_kept() {
    let (mut store, written) = store(FILE, PackOptions::default());
    assert_eq!(store.value(GLOW), None, "not a setting without its pack");
    let vsync = SettingKey::new("video", "vsync");
    let other = match store.value(vsync) {
        Some(FieldValue::Bool(on)) => FieldValue::Bool(!on),
        other => panic!("{other:?}"),
    };
    store.change(vsync, Some(other), Save::Now).unwrap();
    assert!(store.flush(Duration::from_secs(5)));
    let saved = written.lock().unwrap().last().unwrap().clone();
    let (back, _) = self::store(&saved, my_mod());
    assert_eq!(back.value(GLOW), Some(FieldValue::Float(2.0)));
    assert_eq!(back.value(STYLE), Some(text("round")));
    assert_eq!(
        back.layer().mods.get("gone"),
        store.layer().mods.get("gone")
    );
    assert_eq!(back.layer().mods["gone"].len(), 4);
}

/// A new version of the pack may refuse what the file says.
#[test]
fn a_value_its_pack_refuses_is_back_to_its_default() {
    let file = r#"(version: 1, mods: {"my_mod": {"glow": 9.0, "style": "round"}})"#;
    let (store, _) = store(file, my_mod());
    assert_eq!(store.own_value(GLOW), None);
    assert_eq!(store.value(STYLE), Some(text("round")));
    assert_eq!(store.faulty().len(), 1);
    assert!(store.faulty()[0].contains("mods.my_mod.glow"));
}

#[test]
fn what_no_setting_could_hold_is_dropped_alone() {
    let read = read_file(
        r#"(version: 1, mods: {"a": {"list": [1, 2], "good": 1}, "b": 3})"#,
        "client.ron",
    );
    assert_eq!(read.warnings.len(), 2, "{:?}", read.warnings);
    assert_eq!(read.layer.mods.len(), 1);
    assert_eq!(read.layer.mods["a"].len(), 1);
    // And the file is the same once written and read again.
    let again = read_file(&write_file(&read.layer).unwrap(), "client.ron");
    assert_eq!(again.warnings, Vec::<String>::new());
    assert_eq!(again.layer.mods, read.layer.mods);
    assert!(ClientSettingsLayer::default().mods.is_empty());
}

/// A pack named as a section of the game, with a setting named as one of its own.
#[test]
fn a_pack_never_reaches_the_games_settings() {
    let manifest =
        game_content::pack::parse_manifest(r#"(id: "video", version: "1.0.0", api_version: 1)"#)
            .unwrap();
    let declared = r#"(settings: [(name: "vsync", kind: Text())])"#;
    let settings = game_content::client_options::load_client_settings("s", declared).unwrap();
    let mut options = PackOptions::default();
    options.add(&manifest, settings, Vec::new()).unwrap();
    let (mut store, _) = store("(version: 1)", options);
    let theirs = SettingKey::new("mods.video", "vsync");
    let ours = SettingKey::new("video", "vsync");
    let before = store.value(ours);
    store.change(theirs, Some(text("x")), Save::Later).unwrap();
    assert_eq!(store.value(ours), before);
    assert_eq!(store.value(theirs), Some(text("x")));
}

#[test]
fn an_actions_keys_are_keys_the_player_could_choose() {
    let refused = |key: &str| {
        let actions = format!(r#"(actions: [(name: "a", keys: ["{key}"])])"#);
        options("(settings: [])", &actions).unwrap_err().len()
    };
    for key in ["Key", "F3", "F4", "Escape"] {
        assert_eq!(refused(key), 1, "{key}");
    }
    let named = my_mod().actions;
    assert_eq!(named[0].name, "my_mod.map");
    assert_eq!(named[0].pack, "My mod");
}

/// Stage O-13 from the disk: the shipped packs load, a pack's files are read, and an error
/// names its file.
#[test]
fn the_packs_options_are_read_from_their_folders() {
    load_pack_options(&default_content_dir()).unwrap();

    let root = std::env::temp_dir().join(format!("pack-options-{}", std::process::id()));
    let dir = root.join("my_mod");
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write(
        "pack.ron",
        r#"(id: "my_mod", version: "1.0.0", api_version: 1, title: "Big Mod")"#,
    );
    assert!(load_pack_options(&root).unwrap().settings.is_empty());
    write(
        "client_settings.ron",
        r#"(settings: [(name: "on", kind: Switch(default: true))])"#,
    );
    write(
        "client_actions.ron",
        r#"(actions: [(name: "map", keys: ["KeyM"])])"#,
    );
    let options = load_pack_options(&root).unwrap();
    assert_eq!(options.settings[0].meta.pack, "Big Mod");
    assert_eq!(options.actions[0].name, "my_mod.map");
    write(
        "client_actions.ron",
        r#"(actions: [(name: "map", keys: ["Nope"])])"#,
    );
    let error = format!("{:#}", load_pack_options(&root).unwrap_err());
    assert!(
        error.contains("my_mod") && error.contains("Nope"),
        "{error}"
    );
    write("client_settings.ron", "(settings: 3)");
    let error = format!("{:#}", load_pack_options(&root).unwrap_err());
    assert!(error.contains("client_settings.ron:1:"), "{error}");
    std::fs::remove_dir_all(&root).unwrap();
}

/// A pack that gives itself another's id would share its settings and its keys.
#[test]
fn a_pack_named_as_another_adds_no_options() {
    let root = std::env::temp_dir().join(format!("pack-spoof-{}", std::process::id()));
    for folder in ["my_mod", "other"] {
        let dir = root.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("pack.ron"),
            r#"(id: "my_mod", version: "1.0.0", api_version: 1)"#,
        )
        .unwrap();
    }
    let error = format!("{:#}", load_pack_options(&root).unwrap_err());
    std::fs::remove_dir_all(&root).unwrap();
    assert!(
        error.contains("other") && error.contains("must be named"),
        "{error}"
    );
}

/// A pack's action has its buttons of a controller, apart from its keys; the pause's is nobody's.
#[test]
fn a_packs_action_has_its_buttons_too() {
    let read = |action: &str| options("(settings: [])", &format!("(actions: [({action})])"));
    let wave_mod = read(r#"name: "wave", keys: ["KeyH"], pads: ["PadSelect"]"#).unwrap();
    let [wave] = wave_mod.actions.as_slice() else {
        panic!("{:?}", wave_mod.actions);
    };
    assert_eq!(wave.pads, [Trigger::named("PadSelect").unwrap()]);
    assert_eq!(wave.defaults, [Trigger::named("KeyH").unwrap()]);
    for (action, expected) in [
        (r#"name: "a", pads: ["PadStart"]"#, "pauses the game"),
        (r#"name: "a", pads: ["KeyH"]"#, "is not a button"),
        (r#"name: "a", keys: ["PadUp"]"#, "goes in `pads`"),
    ] {
        let errors = read(action).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].to_string().contains(expected), "{errors:?}");
    }
}
