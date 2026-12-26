//! What a page says of a value, and that nothing read from a pack is left out of the pages.

use super::*;

/// A page `blocks`, where `Side` is, and one `items`, where `Most` is.
fn on_a_page(test: impl FnOnce(Writer<'_>)) {
    test(Writer {
        here: "blocks",
        shown: &BTreeMap::from([("Side", "blocks"), ("Most", "items"), ("Table", "items")]),
        constants: &BTreeMap::from([("MAX_ALL".to_owned(), "4096".to_owned())]),
    });
}

#[test]
fn a_value_is_told_as_it_is_written() {
    on_a_page(|page| {
        let told = |value| page.ron(value).unwrap();
        assert_eq!(told("Option<bool>"), "`true` or `false`");
        assert_eq!(told("[u8;3]"), "`(…)` of 3 × whole number, 0 to 255");
        assert_eq!(
            told("Vec<[u8;6]>"),
            "list of `(…)` of 6 × whole number, 0 to 255"
        );
        assert_eq!(told("(f64,f64)"), "`(…)` of number, number");
        assert_eq!(
            told("BTreeMap<String,Vec<crate::blocks::Side>>"),
            "map from text to list of [Side](#side)"
        );
        assert_eq!(told("Most"), "[Most](items.md#most)");
        assert_eq!(
            told("Table<Side>"),
            "[Table](items.md#table) of [Side](#side)"
        );
        assert_eq!(told("Vec<Side<>>"), "list of [Side](#side)");
        assert_eq!(told("Cow<,str>"), "text");
        assert!(page.ron("Unknown").is_err());
        assert!(page.ron("HashMap<String,u8>").is_err());
    });
}

#[test]
fn a_doc_keeps_no_link_to_the_code() {
    on_a_page(|page| {
        assert_eq!(
            page.prose("As [`Self::Dampens`], or [`x`](crate::x), [(0, 1)] and `a[0]`."),
            "As `Dampens`, or `x`, [(0, 1)] and `a[0]`."
        );
        assert_eq!(page.prose("At most [`crate::MAX_ALL`]."), "At most `4096`.");
        assert_eq!(page.cell("one |\n two"), "one \\| two");
    });
}

#[test]
fn only_a_plain_number_is_the_value_of_a_constant() {
    let read = |line| constant(line).map(|(name, value)| format!("{name}={value}"));
    assert_eq!(
        read("pub const MAX: usize = 4_096;"),
        Some("MAX=4096".to_owned())
    );
    assert_eq!(
        read("    pub(crate) const LOW: f64 = -0.5;"),
        Some("LOW=-0.5".to_owned())
    );
    assert_eq!(read("const TWICE: usize = 2 * MAX;"), None);
    assert_eq!(read("const fn of(a: u8) -> u8 {"), None);
}

#[test]
fn a_function_that_reads_a_field_must_be_known() {
    let field = |reader: &str| Field {
        name: "a".to_owned(),
        alias: None,
        doc: String::new(),
        value: "i32".to_owned(),
        needed: Needed::Yes,
        reader: Some(reader.to_owned()),
    };
    assert_eq!(
        reader(&field("units::blocks")),
        Ok(Some("number of blocks"))
    );
    assert!(reader(&field("other")).is_err());
}

/// The real sources: every type is on a page, every page can be made.
#[test]
fn every_file_a_pack_may_hold_has_its_page() {
    let (types, constants) = read(&workspace_root()).unwrap();
    let pages = pages(&types, &constants).unwrap();
    assert_eq!(pages.len(), KINDS.len() + 1);
    assert!(pages["blocks.md"].contains("### `requires_support`"));
}

#[test]
fn a_type_no_page_shows_is_refused() {
    let (mut types, constants) = read(&workspace_root()).unwrap();
    let forgotten = Type {
        name: "Forgotten".to_owned(),
        doc: String::new(),
        shape: Shape::ByHand,
    };
    types.insert(forgotten.name.clone(), forgotten);
    assert!(pages(&types, &constants).unwrap_err().contains("Forgotten"));
}

#[test]
fn a_field_without_a_doc_is_named_unless_the_whole_explains_them_all() {
    let field = |name: &str, doc: &str| Field {
        name: name.to_owned(),
        alias: None,
        doc: doc.to_owned(),
        value: "i32".to_owned(),
        needed: Needed::Yes,
        reader: None,
    };
    let named = |doc: &str, fields: Vec<Field>| {
        let found = Type {
            name: "Size".to_owned(),
            doc: doc.to_owned(),
            shape: Shape::Struct(fields),
        };
        undocumented(&BTreeMap::from([(found.name.clone(), found)]))
    };
    let bare = || vec![field("x", ""), field("y", "")];
    assert_eq!(named("", bare()), ["Size.x", "Size.y"]);
    assert!(named("How wide and high, in blocks.", bare()).is_empty());
    let one = vec![field("x", "How wide."), field("y", "")];
    assert_eq!(named("A size.", one), ["Size.y"]);
}
