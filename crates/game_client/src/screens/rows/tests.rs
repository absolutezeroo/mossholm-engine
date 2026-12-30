use std::num::NonZeroU16;

use game_protocol::{BoundedList, BoundedText};

use super::*;

const LIST: u8 = 0;

fn rows() -> Rows {
    let column = |name: &str, kind| ValueDef {
        name: name.to_owned(),
        kind,
    };
    Rows::new(&ScreenDef {
        lists: vec![ListDef {
            name: "offers".to_owned(),
            columns: vec![
                column("ware", ValueKind::Item),
                column("price", ValueKind::Number { min: 0, max: 10 }),
                column("seller", ValueKind::Text { max_length: 64 }),
                column("new", ValueKind::Flag),
            ],
            reasons: vec!["sold_out".to_owned()],
            search: Vec::new(),
            orders: Vec::new(),
        }],
        ..ScreenDef::default()
    })
}

fn row(number: u64, price: i32, refused: Option<u8>) -> ListRow {
    let columns = vec![
        ScreenValue::Item(Some((ItemTypeId(3), NonZeroU16::MIN))),
        ScreenValue::Number(price),
        ScreenValue::Text(BoundedText::new("Ada").unwrap()),
        ScreenValue::Flag(true),
    ];
    ListRow {
        number: RowNumber(number),
        says: RowSays {
            refused,
            columns: BoundedList::new(columns).unwrap(),
        },
    }
}

fn at(number: u64) -> RowAt {
    RowAt {
        list: LIST,
        number: RowNumber(number),
    }
}

fn ids(rows: &Rows) -> Vec<String> {
    let keys = rows.keys(LIST);
    keys.iter().map(|key| key.id.to_string()).collect()
}

#[test]
fn a_list_grows_as_its_rows_come() {
    let mut rows = rows();
    let states = |rows: &Rows| (rows.holds("offers.loading"), rows.holds("offers.empty"));
    assert_eq!(states(&rows), (false, false), "nothing is shown in it");
    assert!(rows.shown(LIST));
    assert_eq!(states(&rows), (true, false));
    assert!(rows.told(LIST, false, vec![row(9, 1, None), row(4, 2, None)]));
    assert_eq!(states(&rows), (true, false));
    // In the order of their numbers, whatever came first.
    assert_eq!(ids(&rows), ["4", "9"]);
    assert!(rows.told(LIST, true, Vec::new()));
    assert_eq!(states(&rows), (false, false));
    assert!(rows.gone(LIST, &[RowNumber(4), RowNumber(9), RowNumber(77)]));
    assert_eq!(states(&rows), (false, true));
    // Another thing is shown in it: it starts from nothing.
    assert!(rows.told(LIST, false, vec![row(12, 1, None)]));
    assert!(rows.shown(LIST));
    assert_eq!((states(&rows), ids(&rows).len()), ((true, false), 0));
    assert!(!rows.shown(1) && !rows.gone(1, &[]) && !rows.told(1, true, Vec::new()));
}

/// A row that changes is the same row: its list has nothing to place again.
#[test]
fn only_rows_that_come_or_go_change_the_keys() {
    let mut rows = rows();
    rows.shown(LIST);
    rows.told(LIST, true, vec![row(1, 1, None), row(2, 1, None)]);
    let changes = rows.changes(LIST);
    rows.told(LIST, false, vec![row(1, 5, Some(0))]);
    assert_eq!(rows.changes(LIST), changes);
    assert_eq!(
        rows.says(at(1), "price"),
        Some(InRow::Words("5".to_owned()))
    );
    rows.gone(LIST, &[RowNumber(3)]);
    assert_eq!(rows.changes(LIST), changes);
    rows.gone(LIST, &[RowNumber(1)]);
    assert_ne!(rows.changes(LIST), changes);
}

#[test]
fn a_row_says_what_is_in_its_columns() {
    let mut rows = rows();
    rows.shown(LIST);
    rows.told(
        LIST,
        true,
        vec![row(1, 5, None), row(2, 5, Some(0)), row(3, 5, Some(9))],
    );
    let words = |text: &str| Some(InRow::Words(text.to_owned()));
    assert_eq!(rows.says(at(1), "price"), words("5"));
    assert_eq!(rows.says(at(1), "seller"), words("Ada"));
    let ware = ItemTypeId(3);
    assert_eq!(rows.says(at(1), "ware.name"), Some(InRow::Item(ware)));
    assert_eq!(rows.item(at(1), "ware"), Some(ware));
    assert_eq!(rows.fraction(at(1), "price"), Some(0.5));
    let sold_out = Said::Of("offers", "sold_out".to_owned());
    assert_eq!(rows.says(at(1), "why"), Some(InRow::Why(Said::Nothing)));
    assert_eq!(rows.says(at(2), "why"), Some(InRow::Why(sold_out)));
    let unknown = Said::Engine(NOT_ALLOWED);
    assert_eq!(rows.says(at(3), "why"), Some(InRow::Why(unknown)));
    // Those of the screen, and of a row that is gone.
    assert_eq!(rows.says(at(1), "title"), None);
    assert_eq!(rows.says(at(8), "price"), None);

    let chosen = Some(RowNumber(1));
    let holds = |row: u64, name: &str| rows.holds_of(at(row), name, chosen);
    assert_eq!(
        (holds(1, "chosen"), holds(2, "chosen")),
        (Some(true), Some(false))
    );
    assert_eq!(
        (holds(1, "other"), holds(2, "other")),
        (Some(false), Some(true))
    );
    assert_eq!(
        (holds(1, "allowed"), holds(2, "allowed")),
        (Some(true), Some(false))
    );
    assert_eq!(
        (holds(1, "refused"), holds(2, "refused")),
        (Some(false), Some(true))
    );
    assert_eq!((holds(1, "new"), holds(1, "open")), (Some(true), None));
    assert!(rows.allows(at(1)) && !rows.allows(at(2)) && !rows.allows(at(8)));
}

/// Rows that are not of the list's columns are left out, the others kept.
#[test]
fn a_row_of_other_columns_is_left_out() {
    let mut rows = rows();
    rows.shown(LIST);
    let mut short = row(2, 1, None);
    short.says.columns = BoundedList::new(vec![ScreenValue::Number(1)]).unwrap();
    let mut mixed = row(3, 1, None);
    let columns = mixed.says.columns.as_slice().iter().rev().cloned();
    mixed.says.columns = BoundedList::new(columns.collect()).unwrap();
    assert!(!rows.told(LIST, true, vec![short, row(1, 1, None), mixed]));
    assert_eq!(ids(&rows), ["1"]);
}
