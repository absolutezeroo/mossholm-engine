//! A pack's settings and actions: what is read, what is refused and how it is named.

use super::*;

fn setting(kind: &str) -> Result<ClientSetting, String> {
    let src = format!(r#"(settings: [(name: "a", kind: {kind})])"#);
    load_client_settings("p/client_settings.ron", &src)
        .map(|mut settings| settings.remove(0))
        .map_err(|error| error.to_string())
}

#[test]
fn every_kind_is_read_with_its_default() {
    for (kind, default) in [
        ("Switch(default: true)", SettingValue::Bool(true)),
        ("Integer(min: 0, max: 9, default: 3)", SettingValue::Int(3)),
        (
            "Decimal(min: 0.5, max: 2.0, default: 1.0, percent: true, exponential: true)",
            SettingValue::Float(1.0),
        ),
        ("Text()", SettingValue::Text(String::new())),
        (
            r#"Choice(options: ["x", "y"], default: "y")"#,
            SettingValue::Text("y".to_owned()),
        ),
    ] {
        let setting = setting(kind).unwrap();
        assert_eq!(setting.kind.default_value(), default, "{kind}");
        assert_eq!(setting.page, OptionPage::Pack);
        assert_eq!(setting.level, OptionLevel::Player);
    }
}

#[test]
fn a_declaration_that_cannot_hold_is_refused_by_name() {
    for (kind, said) in [
        (
            "Integer(min: 0, max: 9, default: 10)",
            "`a`.default: 10 is out of range",
        ),
        ("Integer(min: 9, max: 0, default: 5)", "`a`.min"),
        ("Integer(min: 0, max: 9000000000, default: 5)", "`a`.min"),
        ("Integer(min: 0, max: 9, default: 5, step: 0)", "`a`.step"),
        ("Decimal(min: 0.0, max: inf, default: 1.0)", "`a`.min"),
        ("Decimal(min: 0.0, max: 1.0, default: NaN)", "`a`.default"),
        (
            "Decimal(min: 0.0, max: 1.0, default: 0.0, percent: true)",
            "`a`.percent",
        ),
        (
            "Decimal(min: 0.0, max: 1.0, default: 1.0, exponential: true)",
            "`a`.exponential",
        ),
        (
            r#"Text(default: "abc", max_length: 2)"#,
            "`a`.default: 3 characters",
        ),
        ("Text(max_length: 100000)", "`a`.max_length"),
        (r#"Choice(options: ["x"], default: "x")"#, "`a`.options"),
        (
            r#"Choice(options: ["x", "x"], default: "x")"#,
            "already used",
        ),
        (
            r#"Choice(options: ["x", "y"], default: "z")"#,
            "`z` is not one of x, y",
        ),
        ("Switch(default: true, colour: 3)", "colour"),
    ] {
        let error = setting(kind).unwrap_err();
        assert!(error.contains(said), "{kind}: {error}");
        assert!(error.contains("p/client_settings.ron"), "{error}");
    }
}

#[test]
fn a_value_is_checked_by_the_kinds_own_rule() {
    let decimal = setting("Decimal(min: 0.0, max: 2.0, default: 1.0)")
        .unwrap()
        .kind;
    assert_eq!(
        decimal.check(SettingValue::Int(2)),
        Ok(SettingValue::Float(2.0)),
        "typed without its decimals"
    );
    for refused in [
        SettingValue::Int(3),
        SettingValue::Float(f32::NAN),
        SettingValue::Bool(true),
        SettingValue::Text("1.0".to_owned()),
    ] {
        assert!(decimal.check(refused.clone()).is_err(), "{refused:?}");
    }
    let text = setting("Text(max_length: 3)").unwrap().kind;
    assert!(text.check(SettingValue::Text("été".to_owned())).is_ok());
    assert!(text.check(SettingValue::Text("a\nb".to_owned())).is_err());
}

#[test]
fn names_keys_and_counts_are_bounded_and_every_error_is_reported() {
    let long = "x".repeat(MAX_OPTION_NAME + 1);
    let src = format!(
        r#"(actions: [
            (name: "Open"),
            (name: "map", keys: ["", "{long}"]),
            (name: "map", keys: ["KeyA", "KeyB", "KeyC"]),
        ])"#
    );
    let Err(LoadError::Invalid(errors)) = load_client_actions("p/client_actions.ron", &src) else {
        panic!("refused");
    };
    assert_eq!(errors.len(), 5, "{errors:?}");

    let entries = |count: usize| {
        let entries: String = (0..count).map(|i| format!(r#"(name: "a{i}"),"#)).collect();
        load_client_actions("f", &format!("(actions: [{entries}])"))
    };
    assert_eq!(
        entries(MAX_CLIENT_OPTIONS).unwrap().len(),
        MAX_CLIENT_OPTIONS
    );
    assert!(entries(MAX_CLIENT_OPTIONS + 1).is_err());
}

/// The words are the language files': written here, they would be in one language for ever.
#[test]
fn a_text_written_in_the_declaration_is_refused() {
    for field in [r#"label: "A""#, r#"doc: "A""#] {
        let src = format!(r#"(settings: [(name: "a", {field}, kind: Switch(default: true))])"#);
        assert!(load_client_settings("f", &src).is_err(), "{field}");
    }
}

#[test]
fn an_option_names_the_texts_it_needs() {
    let choice = setting(r#"Choice(options: ["x", "y"], default: "y")"#).unwrap();
    assert_eq!(
        choice.text_keys("p"),
        [
            "p.setting.a.choice.x",
            "p.setting.a.choice.y",
            "p.setting.a"
        ]
    );
    let actions = load_client_actions("f", r#"(actions: [(name: "map")])"#).unwrap();
    assert_eq!(actions[0].text_key("p"), "p.action.map");
}

#[test]
fn a_syntax_error_names_the_file_and_its_line() {
    let error = load_client_actions("p/client_actions.ron", "(\n actoins: [])").unwrap_err();
    assert!(
        error.to_string().contains("p/client_actions.ron:2:"),
        "{error}"
    );
}

/// The untagged value survives the player's file.
#[test]
fn a_value_reads_back_as_it_was_written() {
    for value in [
        SettingValue::Bool(false),
        SettingValue::Int(-4),
        SettingValue::Float(0.35),
        SettingValue::Float(2.0),
        SettingValue::Text("plain".to_owned()),
    ] {
        let text = ron::to_string(&value).unwrap();
        let read: ron::Value = ron::from_str(&text).unwrap();
        assert_eq!(read.into_rust::<SettingValue>().unwrap(), value, "{text}");
    }
}
