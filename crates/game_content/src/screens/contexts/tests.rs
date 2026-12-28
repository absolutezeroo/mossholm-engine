//! What the table says, for each kind as a file writes it.

use super::super::load::parse;
use super::*;

/// The kinds taken by a menu, by a screen and by a display.
const EACH: [(&str, [bool; 3]); 30] = [
    ("Panel", [true, true, true]),
    (r#"Text(value: "a")"#, [true, true, true]),
    (r#"Image(texture: "a")"#, [true, true, true]),
    ("Progress()", [true, false, true]),
    ("Button(on_click: [])", [true, true, false]),
    (r#"Slot(group: "a", index: 0)"#, [true, true, false]),
    (r#"SlotGrid(group: "a", columns: 1)"#, [true, true, false]),
    (r#"Dropdown(of: "a")"#, [true, true, false]),
    (r#"Radio(of: "a")"#, [true, true, false]),
    ("Scroll", [true, false, false]),
    ("Popup", [true, false, false]),
    ("Actions", [true, false, false]),
    (r#"TextField(of: "a")"#, [true, false, false]),
    (r#"Switch(of: "a")"#, [true, false, false]),
    (r#"Cycler(of: "a")"#, [true, false, false]),
    (r#"List(of: "a")"#, [true, false, false]),
    ("Icon()", [true, false, false]),
    (r#"Preview(fallback: ["a"])"#, [true, false, false]),
    ("GameName()", [true, false, false]),
    ("Notice()", [true, false, false]),
    ("Version()", [true, false, false]),
    ("Status()", [true, false, false]),
    ("Figure()", [false, true, false]),
    ("Made()", [false, true, false]),
    ("Recipes(columns: 1, rows: 1)", [false, true, false]),
    ("RecipeSearch()", [false, true, false]),
    ("RecipeTabs(columns: 1)", [false, true, false]),
    ("Catalogue(columns: 1, rows: 1)", [false, true, false]),
    ("CatalogueSearch()", [false, true, false]),
    ("Discard()", [false, true, false]),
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
        "no Button in a display: it goes in a menu or a mod's screen only"
    );
}
