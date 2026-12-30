use game_content::screens::InputKind;

use super::*;
use crate::screens::Lists;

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
    let way = |session: &ScreenSession| {
        let shown = Shown::of(&defs, Some(session)).expect("open");
        assert_eq!(shown.name, "ns:ask");
        shown.inputs.get("way").cloned()
    };
    let text = |text: &str| ScriptParam::Text(text.to_owned());
    assert_eq!(way(&session), Some(text("left")));

    let lists = Lists::default();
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
