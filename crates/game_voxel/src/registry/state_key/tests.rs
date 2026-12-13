use proptest::prelude::*;

use super::*;

fn key(text: &str) -> StateKey {
    StateKey::parse(text).unwrap()
}

#[test]
fn bare_and_stateful_keys_parse_and_print_back() {
    let stone = key("core:stone");
    assert_eq!(stone.block(), "core:stone");
    assert!(stone.properties().is_empty() && stone.is_canonical());
    assert_eq!(stone.to_string(), "core:stone");

    let furnace = key("core:furnace[facing=north,lit=false]");
    assert_eq!(furnace.block(), "core:furnace");
    assert_eq!(furnace.property("facing"), Some("north"));
    assert_eq!(furnace.property("lit"), Some("false"));
    assert_eq!(furnace.property("age"), None);
    assert!(furnace.is_canonical());
    assert_eq!(furnace.to_string(), "core:furnace[facing=north,lit=false]");
}

/// A stored key from an older pack may list its properties in another order: parsed, not
/// canonical, sorted by `canonical`.
#[test]
fn unsorted_properties_parse_and_sort() {
    let unsorted = key("core:furnace[lit=true,facing=east]");
    assert!(!unsorted.is_canonical());
    let sorted = unsorted.canonical();
    assert!(sorted.is_canonical());
    assert_eq!(sorted.to_string(), "core:furnace[facing=east,lit=true]");
    assert_eq!(StateKey::bare("core:stone").unwrap(), key("core:stone"));
    assert!(StateKey::bare("core:log[axis=y]").is_err());
}

#[test]
fn malformed_keys_are_refused() {
    let long = format!("core:{}", "a".repeat(MAX_BLOCK_NAME_LEN));
    // Seventeen one-letter properties: within the length bound, past the count.
    let many = format!(
        "core:x[{}]",
        ('a'..='q')
            .map(|name| format!("{name}=v"))
            .collect::<Vec<_>>()
            .join(",")
    );
    assert!(many.len() <= MAX_BLOCK_NAME_LEN);
    let cases: [(&str, fn(&StateKeyError) -> bool); 15] = [
        ("", |e| matches!(e, StateKeyError::InvalidBlock(_))),
        ("stone", |e| matches!(e, StateKeyError::InvalidBlock(_))),
        ("Core:stone", |e| {
            matches!(e, StateKeyError::InvalidBlock(_))
        }),
        ("core:stone[", |e| matches!(e, StateKeyError::Unclosed(_))),
        ("core:stone[[a=b]]", |e| {
            matches!(e, StateKeyError::InvalidProperty(_))
        }),
        ("core:stone[a=b]x", |e| {
            matches!(e, StateKeyError::Trailing(_))
        }),
        ("core:stone[]", |e| matches!(e, StateKeyError::EmptyList(_))),
        ("core:stone[a]", |e| {
            matches!(e, StateKeyError::InvalidProperty(_))
        }),
        ("core:stone[a=]", |e| {
            matches!(e, StateKeyError::InvalidProperty(_))
        }),
        ("core:stone[=b]", |e| {
            matches!(e, StateKeyError::InvalidProperty(_))
        }),
        ("core:stone[a=b,]", |e| {
            matches!(e, StateKeyError::InvalidProperty(_))
        }),
        ("core:stone[a=B]", |e| {
            matches!(e, StateKeyError::InvalidProperty(_))
        }),
        ("core:stone[a=b,a=c]", |e| {
            matches!(e, StateKeyError::DuplicateProperty(_))
        }),
        ("core:stone[a=b=c]", |e| {
            matches!(e, StateKeyError::InvalidProperty(_))
        }),
        ("core:st one", |e| {
            matches!(e, StateKeyError::InvalidBlock(_))
        }),
    ];
    for (text, expected) in cases {
        let error = StateKey::parse(text).unwrap_err();
        assert!(expected(&error), "{text:?}: {error:?}");
    }
    assert!(matches!(
        StateKey::parse(&long),
        Err(StateKeyError::TooLong { .. })
    ));
    assert_eq!(
        StateKey::parse(&many),
        Err(StateKeyError::TooManyProperties)
    );
}

proptest! {
    /// Any key built from valid parts prints and parses back to itself, and its canonical
    /// form is canonical, with the same properties.
    #[test]
    fn keys_round_trip(
        block in "[a-z]{1,8}:[a-z0-9_]{1,12}",
        names in proptest::collection::btree_set("[a-z_]{1,6}", 0..5),
        value in "[a-z0-9_]{1,6}",
        reverse in any::<bool>(),
    ) {
        let mut properties: Vec<(String, String)> =
            names.into_iter().map(|name| (name, value.clone())).collect();
        if reverse {
            properties.reverse();
        }
        let built = StateKey { block, properties };
        let text = built.to_string();
        let parsed = StateKey::parse(&text).unwrap();
        prop_assert_eq!(&parsed, &built);
        let canonical = parsed.canonical();
        prop_assert!(canonical.is_canonical());
        prop_assert_eq!(canonical.properties().len(), built.properties().len());
    }

    /// Any text either parses or is refused; never a panic.
    #[test]
    fn any_text_parses_or_is_refused(text in "\\PC{0,120}") {
        let _ = StateKey::parse(&text);
    }
}
