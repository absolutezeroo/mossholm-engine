use std::num::NonZeroU16;

use game_content::screens::{ScreenDef, ValueDef, ValueKind};
use game_protocol::{BoundedList, BoundedText, ListRow, RowNumber, RowSays};

use super::*;

const LIST: u8 = 0;

/// What a player who reads English calls the items, then one who reads French.
fn english(item: ItemTypeId) -> String {
    ["Bread", "Iron pick", "Apple"][usize::from(item.0)].to_owned()
}

fn french(item: ItemTypeId) -> String {
    ["Pain", "Pioche en fer", "Pomme"][usize::from(item.0)].to_owned()
}

fn row(number: u64, (item, price, seller, new): (Option<u16>, i32, &str, bool)) -> ListRow {
    let columns = vec![
        ScreenValue::Item(item.map(|item| (ItemTypeId(item), NonZeroU16::MIN))),
        ScreenValue::Number(price),
        ScreenValue::Text(BoundedText::new(seller).unwrap()),
        ScreenValue::Flag(new),
    ];
    ListRow {
        number: RowNumber(number),
        says: RowSays {
            refused: None,
            columns: BoundedList::new(columns).unwrap(),
        },
    }
}

/// A list of four rows, whose orders are its price, its ware, its seller and whether it is new.
fn offers() -> Rows {
    let column = |name: &str, kind| ValueDef {
        name: name.to_owned(),
        kind,
    };
    let names = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    let mut rows = Rows::new(&ScreenDef {
        lists: vec![ListDef {
            name: "offers".to_owned(),
            columns: vec![
                column("ware", ValueKind::Item),
                column("price", ValueKind::Number { min: -9, max: 99 }),
                column("seller", ValueKind::Text { max_length: 64 }),
                column("new", ValueKind::Flag),
            ],
            reasons: Vec::new(),
            search: names(&["ware", "seller"]),
            orders: names(&["price", "ware", "seller", "new"]),
        }],
        ..ScreenDef::default()
    });
    rows.shown(LIST);
    let told = vec![
        row(1, (Some(0), 10, "Zoé", false)),
        row(2, (Some(1), 9, "Ada 10", true)),
        row(3, (Some(2), -2, "Ada 9", false)),
        row(4, (None, 9, "bob", true)),
    ];
    assert!(rows.told(LIST, true, told));
    rows
}

fn ids(rows: &mut Rows) -> Vec<String> {
    rows.arrange(&english);
    let keys = rows.keys(LIST);
    keys.iter().map(|key| key.id.to_string()).collect()
}

fn look_for(rows: &mut Rows, typed: &str) -> Vec<String> {
    rows.search(LIST, typed.to_owned());
    ids(rows)
}

#[test]
fn a_search_reads_the_texts_and_the_names_of_items() {
    let mut rows = offers();
    let changes = rows.changes(LIST);
    assert_eq!(look_for(&mut rows, "ada"), ["2", "3"]);
    assert_ne!(rows.changes(LIST), changes);
    assert_eq!(rows.found("offers.found"), Some((2, 4)));
    assert_eq!(
        look_for(&mut rows, "ZOE"),
        ["1"],
        "accents count for nothing"
    );
    assert_eq!(look_for(&mut rows, "ada iron"), ["2"], "one word in each");
    assert_eq!(look_for(&mut rows, "10"), ["2"], "no price");
    assert!(rows.holds("offers.searching") && !rows.holds("offers.no_match"));
    assert!(look_for(&mut rows, "wood").is_empty());
    assert!(rows.holds("offers.no_match") && !rows.holds("offers.empty"));
    // Blanks look for nothing, but are there to be emptied.
    assert_eq!(look_for(&mut rows, "  ").len(), 4);
    assert!(rows.holds("offers.searching"));
    assert_eq!(look_for(&mut rows, "").len(), 4);
    assert!(!rows.holds("offers.searching"));
    assert_eq!(rows.found("offers.count"), None);
}

#[test]
fn a_list_goes_by_each_of_its_columns() {
    let mut rows = offers();
    let mut order = |order: usize| {
        rows.put_in_order(LIST, order);
        assert_eq!(rows.order(LIST), order);
        ids(&mut rows)
    };
    // Those that are equal stay as they were given.
    assert_eq!(order(1), ["3", "2", "4", "1"]);
    // None, Apple, Bread, Iron pick.
    assert_eq!(order(2), ["4", "3", "1", "2"]);
    // Numbers by what they are worth, letters whatever their case.
    assert_eq!(order(3), ["3", "2", "4", "1"]);
    assert_eq!(order(4), ["2", "4", "1", "3"]);
    assert_eq!(order(0), ["1", "2", "3", "4"]);
    rows.put_in_order(LIST, 9);
    assert_eq!(rows.order(LIST), 0, "there is no such order");
}

#[test]
fn an_order_is_turned_round() {
    let mut rows = offers();
    assert!(rows.turn("offers.reverse"));
    assert!(rows.holds("offers.reversed"));
    assert_eq!(ids(&mut rows), ["4", "3", "2", "1"]);
    rows.put_in_order(LIST, 1);
    assert_eq!(ids(&mut rows), ["1", "2", "4", "3"]);
    assert!(rows.turn("offers.reverse"));
    assert_eq!(ids(&mut rows), ["3", "2", "4", "1"]);
    for other in ["offers.clear", "wares.reverse", "reverse", "choose"] {
        assert!(!rows.turn(other), "{other}");
    }
}

/// What the server tells changes what is found and where, and nothing when it does not.
#[test]
fn rows_that_change_are_arranged_again() {
    let mut rows = offers();
    rows.put_in_order(LIST, 1);
    look_for(&mut rows, "ada");
    assert!(!rows.is_stale());
    let changes = rows.changes(LIST);
    // Still the first.
    rows.told(LIST, false, vec![row(3, (Some(2), 0, "Ada 9", false))]);
    assert!(rows.is_stale());
    assert_eq!(ids(&mut rows), ["3", "2"]);
    assert_eq!(
        rows.changes(LIST),
        changes,
        "the same rows, in the same order"
    );
    rows.told(LIST, false, vec![row(3, (Some(2), 20, "Ada 9", false))]);
    assert_eq!(ids(&mut rows), ["2", "3"]);
    rows.told(LIST, false, vec![row(2, (Some(1), 9, "Eve", true))]);
    assert_eq!(ids(&mut rows), ["3"]);
    rows.told(LIST, false, vec![row(5, (Some(0), 1, "Ada", true))]);
    assert_eq!(ids(&mut rows), ["5", "3"]);
    rows.gone(LIST, &[RowNumber(5)]);
    assert_eq!(ids(&mut rows), ["3"]);
    // Another thing is shown in it: what is typed stays, and nothing of the rows before.
    rows.shown(LIST);
    assert!(ids(&mut rows).is_empty());
    assert!(rows.holds("offers.loading") && !rows.holds("offers.no_match"));
    assert_eq!(rows.typed(LIST), "ada");
}

/// A list nobody arranges costs nothing more than its rows.
#[test]
fn a_list_as_it_was_given_is_never_arranged() {
    let mut rows = offers();
    rows.told(LIST, false, vec![row(3, (Some(2), 0, "Ada", false))]);
    rows.gone(LIST, &[RowNumber(1)]);
    assert!(!rows.is_stale());
    assert_eq!(rows.found("offers.found"), Some((3, 3)));
}

#[test]
fn a_search_reads_the_names_of_the_players_language() {
    let mut rows = offers();
    assert!(look_for(&mut rows, "pomme").is_empty());
    rows.renamed();
    rows.arrange(&french);
    let keys = rows.keys(LIST);
    assert_eq!(keys.len(), 1);
    assert_eq!(&*keys[0].id, "3");
}
