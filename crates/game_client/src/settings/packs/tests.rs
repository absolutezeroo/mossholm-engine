//! The packs' settings in the store and in `client.ron`.

use std::time::Duration;

use super::*;
use crate::settings::layer::{read_file, write_file};
use crate::settings::{ClientSettingsLayer, Save, SettingError, SettingsStore, store_for_tests};

const SETTINGS: &str = r#"(settings: [
    (name: "glow", label: "Glow", doc: "How it shines.",
     kind: Decimal(min: 0.0, max: 2.0, default: 1.0, step: 0.5)),
    (name: "style", label: "Style", page: Video,
     kind: Choice(options: [("plain", "Plain"), ("round", "Round")], default: "plain")),
])"#;

const ACTIONS: &str = r#"(actions: [
    (name: "map", label: "Open the map", keys: ["KeyM"]),
    (name: "wave", label: "Wave", keys: ["KeyW", "KeyH"]),
])"#;

/// What the pack `my_mod` adds.
pub(crate) fn my_mod() -> PackOptions {
    options(SETTINGS, ACTIONS).unwrap()
}

fn options(settings: &str, actions: &str) -> Result<PackOptions, Vec<ContentError>> {
    let manifest =
        game_content::parse_manifest(r#"(id: "my_mod", version: "1.0.0", api_version: 1)"#)
            .unwrap();
    let mut options = PackOptions::default();
    options
        .add(
            &manifest,
            game_content::load_client_settings("s", settings).unwrap(),
            game_content::load_client_actions("a", actions).unwrap(),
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
        game_content::parse_manifest(r#"(id: "video", version: "1.0.0", api_version: 1)"#).unwrap();
    let declared = r#"(settings: [(name: "vsync", label: "V", kind: Text())])"#;
    let settings = game_content::load_client_settings("s", declared).unwrap();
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
        let actions = format!(r#"(actions: [(name: "a", label: "A", keys: ["{key}"])])"#);
        options("(settings: [])", &actions).unwrap_err().len()
    };
    for key in ["Key", "F3", "F4", "Escape"] {
        assert_eq!(refused(key), 1, "{key}");
    }
    let named = my_mod().actions;
    assert_eq!(named[0].name, "my_mod.map");
    assert_eq!(named[0].pack, "My mod");
}
