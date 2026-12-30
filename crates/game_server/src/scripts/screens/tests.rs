use game_content::screens::{ListDef, ValueDef, ValueKind};
use game_protocol::PlayerId;

use super::*;
use crate::screens::{Audience, NewRow};

fn definition() -> ScreenDef {
    let names = |names: [&str; 2]| names.map(str::to_owned).to_vec();
    ScreenDef {
        inputs: vec![InputDef {
            name: "way".to_owned(),
            kind: InputKind::Choice {
                options: names(["left", "right"]),
                start: None,
            },
            reasons: names(["shut", "far"]),
        }],
        ..ScreenDef::default()
    }
}

/// Scripts give and read names; one that is not of the file changes nothing and is told as an error.
#[test]
fn scripts_go_by_the_names_of_the_file() {
    let definition = definition();
    let defs = ScreenDefs::new([("ns:ask".to_owned(), definition.clone())].into());
    let mut session = ScreenSession::default();
    assert!(Shown::of(&defs, Some(&session)).is_none(), "none is open");
    session.open(0);
    let lists = Lists::default();
    let way = |session: &ScreenSession| {
        let shown = Shown::of(&defs, Some(session)).expect("open");
        assert_eq!(shown.name, "ns:ask");
        assert_eq!(shown.input(&lists, "gone"), None);
        shown.input(&lists, "way")
    };
    let text = |text: &str| ScriptParam::Text(text.to_owned());
    assert_eq!(way(&session), Some(text("left")));

    let shown = OnScreen {
        definition: &definition,
        lists: &lists,
    };
    let set = |session: &mut ScreenSession, name, to: Option<ScriptParam>| {
        super::set((shown, session), name, to.as_ref())
    };
    assert_eq!(set(&mut session, "way", Some(text("right"))), Ok(()));
    for (name, wrong) in [
        ("way", Some(text("up"))),
        ("way", Some(ScriptParam::Int(0))),
        ("way", None),
        ("gone", Some(text("left"))),
    ] {
        assert!(set(&mut session, name, wrong).is_err());
    }
    assert_eq!(way(&session), Some(text("right")));

    let mut refuse = |option, why| super::refuse((&definition, &mut session), ("way", option), why);
    assert_eq!(refuse("left", Some("far")), Ok(()));
    assert_eq!(refuse("left", None), Ok(()));
    assert!(refuse("left", Some("late")).is_err());
    assert!(refuse("up", Some("shut")).is_err());
}

/// A script names a row by its id. What it reads is of now: a row that another script took away is not there, though the
/// screen was looked at before.
#[test]
fn a_row_is_set_and_read_by_its_id() {
    let offers = "offers".to_owned();
    let definition = ScreenDef {
        inputs: vec![InputDef {
            name: "offer".to_owned(),
            kind: InputKind::Row { of: offers.clone() },
            reasons: Vec::new(),
        }],
        lists: vec![ListDef {
            name: offers,
            columns: vec![ValueDef {
                name: "ready".to_owned(),
                kind: ValueKind::Flag,
            }],
            reasons: Vec::new(),
            search: Vec::new(),
            orders: Vec::new(),
        }],
        ..ScreenDef::default()
    };
    let defs = ScreenDefs::new([("ns:market".to_owned(), definition.clone())].into());
    let wares = ("ns", "wares");
    let row = |id: &str| NewRow {
        id: id.to_owned(),
        refused: false,
        body: Box::default(),
    };
    let mut lists = Lists::default();
    let made = lists.create(wares, (0, 0), Audience::Everyone);
    made.expect("made");
    lists
        .set(wares, vec![row("bread"), row("salt")])
        .expect("set");
    let mut session = ScreenSession::default();
    session.open(0);

    let text = |text: &str| ScriptParam::Text(text.to_owned());
    let set = |session: &mut ScreenSession, lists: &Lists, to: Option<ScriptParam>| {
        let shown = OnScreen {
            definition: &definition,
            lists,
        };
        super::set((shown, session), "offer", to.as_ref())
    };
    let read = |session: &ScreenSession, lists: &Lists| {
        let shown = Shown::of(&defs, Some(session)).expect("open");
        let now = shown.input(lists, "offer");
        assert_eq!(shown.settled(lists).input(&Lists::default(), "offer"), now);
        now
    };
    assert!(
        set(&mut session, &lists, Some(text("bread"))).is_err(),
        "nothing is shown"
    );
    let shown = session.show_list(&lists, PlayerId::FIRST, wares, 0);
    shown.expect("shown");
    assert_eq!(read(&session, &lists), None);
    for wrong in [text("gone"), ScriptParam::Int(1), ScriptParam::Bool(false)] {
        assert!(set(&mut session, &lists, Some(wrong)).is_err());
    }
    assert_eq!(set(&mut session, &lists, Some(text("bread"))), Ok(()));
    assert_eq!(read(&session, &lists), Some(text("bread")));
    assert_eq!(set(&mut session, &lists, None), Ok(()));
    assert_eq!(read(&session, &lists), None);

    assert_eq!(set(&mut session, &lists, Some(text("salt"))), Ok(()));
    let before = Shown::of(&defs, Some(&session)).expect("open");
    lists.remove(wares, ["salt"]).expect("removed");
    assert_eq!(before.input(&lists, "offer"), None);
    lists.set(wares, vec![row("salt")]).expect("set");
    assert_eq!(
        before.input(&lists, "offer"),
        None,
        "another of the same id"
    );
}

/// Nothing without a name, whatever the count; with one, a known item and a count that a stack's number holds.
#[test]
fn an_item_is_shown_with_a_count_or_emptied() {
    let kind = ItemTypeId(4);
    let shown =
        |item, count| super::shown_item(item, count, |name| (name == "ns:item").then_some(kind));
    let stack = |count| Ok(NonZeroU16::new(count).map(|count| (kind, count)));
    let refused = Err("no such item, or no count of it");
    assert_eq!(shown(Some("ns:item"), 1), stack(1));
    assert_eq!(shown(Some("ns:item"), 65_535), stack(65_535));
    for count in [0, 65_536, u32::MAX] {
        assert_eq!(shown(Some("ns:item"), count), refused, "{count}");
    }
    for count in [0, 1] {
        assert_eq!(shown(Some("ns:gone"), count), refused, "{count}");
    }
    for count in [0, 1, u32::MAX] {
        assert_eq!(shown(None, count), Ok(None), "{count}");
    }
}
