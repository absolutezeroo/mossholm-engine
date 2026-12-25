//! What the rows make of the settings' metadata, without a screen.

use super::*;
use crate::settings::{setting_fields, store_for_tests};

fn meta(section: &'static str, field: &'static str) -> FieldMeta {
    let key = SettingKey::new(section, field);
    setting_fields()
        .into_iter()
        .find(|meta| meta.key == key)
        .unwrap()
}

#[test]
fn typed_numbers_are_read_with_a_comma_or_a_point() {
    let decimal = FieldKind::Decimal { min: 0.0, max: 1.0 };
    let whole = FieldKind::Integer { min: 0, max: 9 };
    assert_eq!(read_text(" 0,5 ", decimal), Ok(FieldValue::Float(0.5)));
    assert_eq!(read_text("0.5", decimal), Ok(FieldValue::Float(0.5)));
    assert_eq!(read_text("7", whole), Ok(FieldValue::Int(7)));
    for (typed, kind) in [
        ("inf", decimal),
        ("NaN", decimal),
        ("", whole),
        ("1.5", whole),
    ] {
        assert!(read_text(typed, kind).is_err(), "{typed}");
    }
}

/// What the player typed is refused in their language; the setting's own rule only has the log's.
#[test]
fn a_number_out_of_range_says_its_range() {
    let fov = FieldKind::Integer { min: 30, max: 110 };
    let refused = read_text("500", fov).unwrap_err();
    assert_eq!(
        refused.word(&Texts::default()),
        "500 is out of range: expected 30 to 110"
    );
}

/// The players' numbers are sliders, the others typed (every value must be reachable).
#[test]
fn only_the_players_pages_have_sliders() {
    for meta in setting_fields() {
        let number = matches!(
            meta.kind,
            FieldKind::Integer { .. } | FieldKind::Decimal { .. }
        );
        assert_eq!(
            slider_of(&meta).is_some(),
            number && meta.page != Page::Advanced,
            "{}",
            meta.key
        );
    }
}

#[test]
fn a_row_says_its_range_its_default_and_when_it_applies() {
    let view = meta("", "view_distance");
    let default = store_for_tests(Vec::new()).0.default_value(view.key);
    let texts = Texts::default();
    let line = explanation(&view, default.as_ref(), &texts);
    assert!(line.ends_with("(2 to 32, default 8 chunks)"), "{line}");
    assert_eq!(badge(&view, None, &texts), None);
    assert_eq!(
        badge(&view, Some("VOXEL_VIEW"), &texts),
        Some("set by VOXEL_VIEW".to_owned())
    );
    assert!(badge(&meta("debug", "graph_history"), None, &texts).is_some());
}

/// The sensitivity in radians per count says nothing to a player.
#[test]
fn the_sensitivity_is_a_percentage_of_its_default() {
    let sensitivity = meta("orbit_camera", "mouse_sensitivity");
    let default = store_for_tests(Vec::new()).0.default_value(sensitivity.key);
    let texts = Texts::default();
    let format = Format::of(&sensitivity, default.as_ref(), &texts);
    assert_eq!(formatted(&FieldValue::Float(0.003), &format), "100 %");
    assert_eq!(formatted(&FieldValue::Float(0.0015), &format), "50 %");
    assert!(
        explanation(&sensitivity, default.as_ref(), &texts)
            .ends_with("(3 % to 3333 %, default 100 %)")
    );
}

#[test]
fn sections_are_named_in_words() {
    let title = |section| Texts::default().get(&section_key(section));
    assert_eq!(title("far_view"), "Far view");
    assert_eq!(title(""), "General");
}
