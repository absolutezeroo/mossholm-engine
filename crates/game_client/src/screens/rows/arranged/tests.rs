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

/// What the longest list costs a frame that arranges it: `docs/specs/screen-lists.md`, "Performance". In the `profiling`
/// profile, on a machine at rest.
#[test]
#[ignore = "measurement: run it by hand, with --nocapture"]
fn measure_the_arranging_of_the_longest_list() {
    const ROWS: u64 = 5_000;
    /// About what a tick brings to a player.
    const TOLD: u64 = 40;
    const TIMES: u64 = 200;
    let made = |number: u64, turn: u64| {
        let mixed = (number * 7_919 + turn * 31) % 9_973;
        let item = u16::try_from(mixed % 3).unwrap();
        let price = i32::try_from(mixed).unwrap();
        let seller = format!("Seller {}", mixed % 200);
        row(
            number,
            (Some(item), price, &seller, mixed.is_multiple_of(2)),
        )
    };
    let empty = || {
        let mut rows = offers();
        rows.shown(LIST);
        rows
    };
    let whole = || {
        let mut rows = empty();
        assert!(rows.told(
            LIST,
            true,
            (1..=ROWS).map(|number| made(number, 0)).collect()
        ));
        rows
    };
    let timed = |rows: &mut Rows| {
        let start = std::time::Instant::now();
        rows.arrange(&english);
        std::hint::black_box(rows.keys(LIST).len());
        start.elapsed().as_micros()
    };
    let report = |what: &str, mut times: Vec<u128>| {
        times.sort_unstable();
        let at = |part: usize| times[(times.len() - 1) * part / 100];
        println!("{what} | {} | {} | {}", at(50), at(95), at(100));
    };
    println!("{ROWS} rows, in a frame | p50 us | p95 us | longest us");
    let first = (0..20).map(|_| {
        let mut rows = whole();
        rows.put_in_order(LIST, 1);
        timed(&mut rows)
    });
    report("arranged for the first time", first.collect());

    let mut rows = whole();
    for (what, order) in [
        ("by a number", 1),
        ("by the name of an item", 2),
        ("by a text", 3),
    ] {
        let times = (0..TIMES).map(|_| {
            rows.put_in_order(LIST, order);
            timed(&mut rows)
        });
        report(what, times.collect());
    }
    for (what, typed) in [
        ("a search that finds all", "seller"),
        ("one that finds few", "199"),
    ] {
        let times = (0..TIMES).map(|_| {
            rows.search(LIST, typed.to_owned());
            timed(&mut rows)
        });
        report(what, times.collect());
    }
    rows.search(LIST, String::new());
    let changing = (1..=TIMES).map(|turn| {
        let told = (0..TOLD).map(|place| made(1 + (turn * TOLD + place) % ROWS, turn));
        assert!(rows.told(LIST, true, told.collect()));
        timed(&mut rows)
    });
    report("40 rows changed, by a text", changing.collect());

    let mut rows = empty();
    rows.put_in_order(LIST, 3);
    let loading = (0..ROWS / TOLD).map(|turn| {
        let told = (1..=TOLD).map(|place| made(turn * TOLD + place, 0));
        assert!(rows.told(LIST, false, told.collect()));
        timed(&mut rows)
    });
    report("40 more rows, by a text, up to all", loading.collect());
}
