use std::collections::BTreeMap;

use crate::fields::*;
use crate::settings::layer::{ClientSettingsLayer, read_file, write_file};
use crate::settings::tests::uncomment_defaults;
use crate::settings::{ClientSettings, setting_fields};

const PATH: &str = "client.ron";

/// `layer` written as `client.ron` and read back, with nothing refused.
fn through_the_file(layer: &ClientSettingsLayer, key: SettingKey) -> ClientSettingsLayer {
    let read = read_file(&write_file(layer).unwrap(), PATH);
    assert!(read.warnings.is_empty(), "{key}: {:?}", read.warnings);
    read.layer
}

/// Every setting the file holds is offered once, with a doc and a default of its own kind.
#[test]
fn every_setting_of_the_file_has_its_metadata() {
    let fields = setting_fields();
    // Every commented default of the template, and `content_dir`, which it only mentions.
    let (_, in_file) = uncomment_defaults(&ClientSettings::template().unwrap());
    assert_eq!(fields.len(), in_file + 1);
    let mut keys: Vec<String> = fields.iter().map(|field| field.key.to_string()).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), fields.len(), "a key is offered twice");
    let defaults = ClientSettingsLayer::default();
    for field in &fields {
        let value = defaults.value_of(field.key);
        assert!(!field.doc.is_empty(), "{}", field.key);
        assert!(
            matches!(
                (field.kind, &value),
                (FieldKind::Switch, Some(FieldValue::Bool(_)))
                    | (FieldKind::Integer { .. }, Some(FieldValue::Int(_)))
                    | (FieldKind::Decimal { .. }, Some(FieldValue::Float(_)))
                    | (
                        FieldKind::Text
                            | FieldKind::Ron
                            | FieldKind::ScreenSize
                            | FieldKind::Language
                            | FieldKind::Choice { .. },
                        Some(FieldValue::Text(_))
                    )
            ),
            "{}: {:?} holds {value:?}",
            field.key,
            field.kind
        );
    }
}

/// Both ends of every range are accepted and survive the file; just past them is refused and
/// changes nothing.
#[test]
fn both_ends_of_every_range_survive_the_file_and_nothing_past_them() {
    for field in setting_fields() {
        let (ends, past) = match field.kind {
            FieldKind::Integer { min, max } => (
                [FieldValue::Int(min), FieldValue::Int(max)],
                [FieldValue::Int(min - 1), FieldValue::Int(max + 1)],
            ),
            FieldKind::Decimal { min, max } => (
                [FieldValue::Float(min), FieldValue::Float(max)],
                [
                    FieldValue::Float(min.next_down()),
                    FieldValue::Float(max.next_up()),
                ],
            ),
            FieldKind::Switch
            | FieldKind::Text
            | FieldKind::Choice { .. }
            | FieldKind::ScreenSize
            | FieldKind::Language
            | FieldKind::Ron => {
                continue;
            }
        };
        let mut layer = ClientSettingsLayer::default();
        for end in ends {
            assert_eq!(layer.set_field(field.key, Some(end.clone())), Some(Ok(())));
            assert_eq!(layer.value_of(field.key), Some(end.clone()));
            let read = through_the_file(&layer, field.key);
            assert_eq!(read.value_of(field.key), Some(end), "{}", field.key);
        }
        let before = layer.clone();
        for value in past.into_iter().chain([FieldValue::Float(f32::NAN)]) {
            let refused = layer.set_field(field.key, Some(value.clone()));
            assert!(matches!(refused, Some(Err(_))), "{}: {value:?}", field.key);
            assert_eq!(layer, before);
        }
    }
}

/// Every default can be set as it is shown, and survives the file (texts and maps included).
#[test]
fn every_default_is_a_value_the_setting_accepts() {
    let defaults = ClientSettingsLayer::default();
    for field in setting_fields() {
        let shown = defaults.value_of(field.key);
        let mut layer = ClientSettingsLayer::default();
        assert_eq!(layer.set_field(field.key, shown.clone()), Some(Ok(())));
        assert_ne!(layer, defaults, "{}: nothing was set", field.key);
        let read = through_the_file(&layer, field.key);
        assert_eq!(read.value_of(field.key), shown, "{}", field.key);
    }
}

/// The badge and the file's comment agree: what the doc says is read at start-up needs a
/// restart. A scale by factors needs a range above zero.
#[test]
fn the_metadata_agrees_with_the_doc_and_the_range() {
    for field in setting_fields() {
        if field.doc.concat().contains("read at start-up") {
            assert_eq!(field.apply, Apply::Restart, "{}", field.key);
        }
        if field.scale == Scale::Exponential {
            let above_zero = match field.kind {
                FieldKind::Integer { min, .. } => min > 0,
                FieldKind::Decimal { min, .. } => min > 0.0,
                _ => false,
            };
            assert!(above_zero, "{}", field.key);
        }
    }
}

#[test]
fn maps_and_addresses_are_read_from_their_text() {
    let mut layer = ClientSettingsLayer::default();
    let colors = SettingKey::new("appearance", "colors");
    let text = |text: &str| Some(FieldValue::Text(text.to_owned()));
    assert_eq!(
        layer.set_field(colors, text(r#"{"hair": 2}"#)),
        Some(Ok(()))
    );
    assert_eq!(
        layer.appearance.colors,
        Some(BTreeMap::from([("hair".to_owned(), 2)]))
    );
    let parts = SettingKey::new("appearance", "parts");
    assert_eq!(
        layer.set_field(parts, text(r#"["my_mod:wings"]"#)),
        Some(Ok(()))
    );
    assert_eq!(
        layer.appearance.parts,
        Some(["my_mod:wings".to_owned()].into())
    );
    // Not RON, then refused by the file's own rule.
    assert!(matches!(layer.set_field(colors, text("{")), Some(Err(_))));
    let refused = layer.set_field(colors, text(r#"{"Not a name": 2}"#));
    assert!(matches!(refused, Some(Err(_))));
    let address = SettingKey::new("", "connect_addr");
    assert!(matches!(
        layer.set_field(address, text("nowhere")),
        Some(Err(_))
    ));
    assert_eq!(
        layer.set_field(address, text("127.0.0.1:6000")),
        Some(Ok(()))
    );
}

#[test]
fn a_setting_is_named_in_the_file_and_in_the_language_files() {
    let named = |section, field| {
        let key = SettingKey::new(section, field);
        (key.to_string(), key.text_key())
    };
    let names = |file: &str, text: &str| (file.to_owned(), text.to_owned());
    assert_eq!(
        named("fog", "min_end"),
        names("fog.min_end", "mossholm.setting.fog.min_end")
    );
    assert_eq!(
        named("", "view_distance"),
        names("view_distance", "mossholm.setting.view_distance")
    );
    assert_eq!(
        named("mods.my_mod", "glow"),
        names("mods.my_mod.glow", "my_mod.setting.glow")
    );
}

/// The Debug page is the list of `debug_options::shown`: its titles hold only if the two have one order.
#[test]
fn every_element_of_f3_is_a_setting_in_the_same_order() {
    use crate::debug_options::shown::{Entry, SECTION};
    let fields = setting_fields();
    let settings: Vec<SettingKey> = (fields.iter())
        .filter(|field| field.key.section == SECTION)
        .map(|field| {
            assert_eq!(field.page, Page::Debug, "{}", field.key);
            field.key
        })
        .collect();
    let entries: Vec<SettingKey> = Entry::ALL.iter().map(|entry| entry.key()).collect();
    assert_eq!(settings, entries);
}
