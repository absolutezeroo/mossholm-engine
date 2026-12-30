//! What the table says, for each kind as a file writes it.

use super::super::load::parse;
use super::*;

/// The kinds taken by a menu, by a screen, by a row of its lists and by a display.
const EACH: [(&str, [bool; 4]); 30] = [
    ("Panel", [true, true, true, true]),
    (r#"Text(value: "a")"#, [true, true, true, true]),
    (r#"Image(texture: "a")"#, [true, true, true, true]),
    ("Progress()", [true, false, false, true]),
    ("Button(on_click: [])", [true, true, true, false]),
    (r#"Slot(group: "a", index: 0)"#, [true, true, false, false]),
    (
        r#"SlotGrid(group: "a", columns: 1)"#,
        [true, true, false, false],
    ),
    (r#"Dropdown(of: "a")"#, [true, true, false, false]),
    (r#"Radio(of: "a")"#, [true, true, false, false]),
    ("Scroll", [true, true, false, false]),
    ("Popup", [true, false, false, false]),
    ("Actions", [true, false, false, false]),
    (r#"TextField(of: "a")"#, [true, false, false, false]),
    (r#"Switch(of: "a")"#, [true, false, false, false]),
    (r#"Cycler(of: "a")"#, [true, false, false, false]),
    (r#"List(of: "a")"#, [true, true, false, false]),
    ("Icon()", [true, false, true, false]),
    (r#"Preview(fallback: ["a"])"#, [true, false, false, false]),
    ("GameName()", [true, false, false, false]),
    ("Notice()", [true, false, false, false]),
    ("Version()", [true, false, false, false]),
    ("Status()", [true, false, false, false]),
    ("Figure()", [false, true, false, false]),
    ("Made()", [false, true, false, false]),
    ("Recipes(columns: 1, rows: 1)", [false, true, false, false]),
    ("RecipeSearch()", [false, true, false, false]),
    ("RecipeTabs(columns: 1)", [false, true, false, false]),
    (
        "Catalogue(columns: 1, rows: 1)",
        [false, true, false, false],
    ),
    ("CatalogueSearch()", [false, true, false, false]),
    ("Discard()", [false, true, false, false]),
];

#[test]
fn each_kind_goes_where_the_table_says() {
    for (written, places) in EACH {
        let kind: ElementKind = parse("kind", written).unwrap_or_else(|e| panic!("{written}: {e}"));
        for (context, taken) in Context::ALL.into_iter().zip(places) {
            assert_eq!(context.takes(&kind), taken, "{written} in {context:?}");
            assert_eq!(context.refuses(&kind).is_none(), taken, "{written}");
        }
    }
    let button: ElementKind = parse("kind", "Button(on_click: [])").unwrap();
    assert_eq!(
        Context::Display.refuses(&button).unwrap(),
        "no Button in a display: it goes in a menu or a mod's screen or a row of a mod's list only"
    );
}
