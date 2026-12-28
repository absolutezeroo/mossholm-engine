use game_content::screens::InputKind;

use super::*;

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

    let set = |session: &mut ScreenSession, name, to: Option<ScriptParam>| {
        super::set((&definition, session), name, to.as_ref())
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
