use std::sync::LazyLock;

use game_content::screens::{ListDef, ValueDef, ValueKind};

use super::*;

const WAY: u8 = 0;
const GO: u8 = 0;

/// Two actions: `go` commits to the way taken and to its length, `drop` to the way alone.
fn definition() -> ScreenDef {
    let names = |names: &[&str]| {
        names
            .iter()
            .map(|&name| name.to_owned())
            .collect::<Vec<_>>()
    };
    ScreenDef {
        values: vec![
            ValueDef {
                name: "other".to_owned(),
                kind: ValueKind::Flag,
            },
            ValueDef {
                name: "length".to_owned(),
                kind: ValueKind::Number { min: 0, max: 100 },
            },
        ],
        actions: names(&["go", "drop"]),
        inputs: vec![InputDef {
            name: "way".to_owned(),
            kind: InputKind::Choice {
                options: names(&["left", "right", "back"]),
                start: Some("right".to_owned()),
            },
            reasons: names(&["shut"]),
        }],
        confirms: vec![
            ConfirmDef {
                action: "go".to_owned(),
                of: names(&["way", "length"]),
            },
            ConfirmDef {
                action: "drop".to_owned(),
                of: names(&["way"]),
            },
        ],
        ..ScreenDef::default()
    }
}

/// A screen whose lists show nothing: what they add is tested with them (`shown`).
fn on(definition: &ScreenDef) -> OnScreen<'_> {
    static NONE: LazyLock<Lists> = LazyLock::new(Lists::default);
    OnScreen {
        definition,
        lists: &NONE,
    }
}

fn opened() -> (ScreenDef, ScreenSession) {
    let mut session = ScreenSession::default();
    session.open(4);
    (definition(), session)
}

fn length(session: &mut ScreenSession, now: i32) {
    assert!(session.tell(1, ScreenValue::Number(now)));
}

/// What the client was last told of the offers of the action of that place, in this tick; `None` if nothing.
fn offered(definition: &ScreenDef, session: &mut ScreenSession, action: u8) -> Option<Option<u32>> {
    session.settle_offers(on(definition));
    let told = std::mem::take(&mut session.untold);
    told.into_iter().rev().find_map(|message| match message {
        UiToClient::ScreenOffer {
            action: of, offer, ..
        } if of == action => Some(offer),
        _ => None,
    })
}

/// The number of the offer it was just told.
fn number(definition: &ScreenDef, session: &mut ScreenSession, action: u8) -> u32 {
    let told = offered(definition, session, action);
    told.flatten().expect("an offer is told")
}

fn answers(session: &mut ScreenSession) -> Vec<(InputValue, Option<InputAnswer>)> {
    let told = std::mem::take(&mut session.untold);
    told.into_iter()
        .filter_map(|message| match message {
            UiToClient::ScreenInput { now, answer, .. } => Some((now, answer)),
            _ => None,
        })
        .collect()
}

const fn choice(option: u8) -> InputValue {
    InputValue::Choice(option)
}

#[test]
fn an_input_is_judged_held_and_answered() {
    let (screen, mut session) = opened();
    assert_eq!(session.input(&screen, WAY), Some(choice(1)), "its start");
    assert_eq!(session.inputs(on(&screen)), [Held::Choice(1)]);
    assert_eq!(session.give(on(&screen), WAY, &choice(2)), Taken::New);
    assert_eq!(session.give(on(&screen), WAY, &choice(2)), Taken::Same);
    assert_eq!(session.give(on(&screen), WAY, &choice(3)), Taken::No);
    assert_eq!(session.give(on(&screen), 1, &choice(0)), Taken::No);
    assert_eq!(
        answers(&mut session),
        [
            (choice(2), Some(InputAnswer::Accepted)),
            (choice(2), Some(InputAnswer::Accepted)),
            (choice(2), Some(InputAnswer::NotAllowed)),
        ],
        "one each, none for an input there is not"
    );
    // Another screen starts anew.
    session.open(4);
    assert_eq!(session.input(&screen, WAY), Some(choice(1)));
}

#[test]
fn an_option_refused_is_not_taken_until_it_is_allowed_again() {
    let (screen, mut session) = opened();
    assert!(session.refuse_option(&screen, (WAY, 0), Some(0)));
    assert!(session.refuse_option(&screen, (WAY, 0), Some(0)));
    assert!(
        !session.refuse_option(&screen, (WAY, 0), Some(1)),
        "no such reason"
    );
    assert!(
        !session.refuse_option(&screen, (WAY, 3), None),
        "no such option"
    );
    let told = (session.untold.iter())
        .filter(|message| matches!(message, UiToClient::ScreenOption { .. }))
        .count();
    assert_eq!(told, 1);
    assert_eq!(session.give(on(&screen), WAY, &choice(0)), Taken::No);
    assert!(
        session.set_input(on(&screen), WAY, &choice(0)),
        "a script may"
    );
    assert_eq!(session.input(&screen, WAY), Some(choice(0)));
    assert!(session.refuse_option(&screen, (WAY, 0), None));
    assert!(session.set_input(on(&screen), WAY, &choice(2)));
    assert_eq!(session.give(on(&screen), WAY, &choice(0)), Taken::New);
}

/// There is an offer once the value is set, one alone, and it is taken once.
#[test]
fn an_offer_is_taken_once() {
    let (screen, mut session) = opened();
    assert_eq!(offered(&screen, &mut session, GO), None);
    assert!(!session.confirm(on(&screen), GO, 0));
    assert_eq!(offered(&screen, &mut session, GO), Some(None), "told again");
    length(&mut session, 7);
    let offer = number(&screen, &mut session, GO);
    // The same value again changes nothing of it; another value does not count.
    length(&mut session, 7);
    assert!(session.tell(0, ScreenValue::Flag(true)));
    assert_eq!(offered(&screen, &mut session, GO), None);
    assert!(!session.confirm(on(&screen), GO, offer.wrapping_sub(1)));
    assert_eq!(offered(&screen, &mut session, GO), Some(Some(offer)));
    assert!(session.confirm(on(&screen), GO, offer));
    assert!(!session.confirm(on(&screen), GO, offer), "a second press");
    assert_eq!(offered(&screen, &mut session, GO), Some(None));
    // The script says what it is from now on, though it is as it was.
    length(&mut session, 7);
    assert_ne!(number(&screen, &mut session, GO), offer);
}

/// The length of the old way is never taken for the new one.
#[test]
fn a_choice_ends_the_offer_until_its_value_is_set_again() {
    let (screen, mut session) = opened();
    length(&mut session, 7);
    let offer = number(&screen, &mut session, GO);
    // In one frame: another way, then the press.
    assert_eq!(session.give(on(&screen), WAY, &choice(2)), Taken::New);
    assert!(!session.confirm(on(&screen), GO, offer));
    assert_eq!(offered(&screen, &mut session, GO), Some(None));
    length(&mut session, 7);
    assert_ne!(number(&screen, &mut session, GO), offer);
}

#[test]
fn a_value_that_changes_makes_another_offer() {
    let (screen, mut session) = opened();
    length(&mut session, 7);
    let old = number(&screen, &mut session, GO);
    length(&mut session, 9);
    // Not told yet, and already the old one is worth nothing.
    assert!(!session.confirm(on(&screen), GO, old));
    assert_ne!(number(&screen, &mut session, GO), old);
}

/// Nothing commits to an option that is refused by now, though it stays made.
#[test]
fn no_offer_is_made_of_an_option_refused_since() {
    let (screen, mut session) = opened();
    length(&mut session, 7);
    let offer = number(&screen, &mut session, GO);
    assert!(session.refuse_option(&screen, (WAY, 1), Some(0)));
    assert_eq!(session.input(&screen, WAY), Some(choice(1)));
    assert!(!session.confirm(on(&screen), GO, offer));
    assert_eq!(offered(&screen, &mut session, GO), Some(None));
    assert!(session.refuse_option(&screen, (WAY, 1), None));
    assert_ne!(number(&screen, &mut session, GO), offer);
}

/// Without a value nothing is waited for: there is an offer at once, and another after each press.
#[test]
fn an_action_that_commits_to_no_value_has_an_offer_at_once() {
    let (screen, mut session) = opened();
    let drop = 1;
    let offer = number(&screen, &mut session, drop);
    assert!(session.confirm(on(&screen), drop, offer));
    assert!(!session.confirm(on(&screen), drop, offer), "a second press");
    assert_ne!(number(&screen, &mut session, drop), offer);
}

#[test]
fn a_closed_screen_holds_nothing() {
    let (screen, mut session) = opened();
    session.give(on(&screen), WAY, &choice(2));
    assert!(session.dismiss());
    assert_eq!(session.input(&screen, WAY), None);
    assert!(!session.set_input(on(&screen), WAY, &choice(0)));
    assert!(!session.refuse_option(&screen, (WAY, 0), Some(0)));
    assert!(!session.confirm(on(&screen), 1, 1));
}

/// Its list shows nothing: the input of a row holds none, takes none of any number, and nobody is committed to it.
#[test]
fn a_row_there_is_not_is_neither_taken_nor_committed_to() {
    let screen = ScreenDef {
        actions: vec!["buy".to_owned()],
        inputs: vec![InputDef {
            name: "offer".to_owned(),
            kind: InputKind::Row {
                of: "offers".to_owned(),
            },
            reasons: Vec::new(),
        }],
        confirms: vec![ConfirmDef {
            action: "buy".to_owned(),
            of: vec!["offer".to_owned()],
        }],
        lists: vec![ListDef {
            name: "offers".to_owned(),
            columns: vec![ValueDef {
                name: "price".to_owned(),
                kind: ValueKind::Number { min: 0, max: 9 },
            }],
            reasons: Vec::new(),
            search: Vec::new(),
            orders: Vec::new(),
        }],
        ..ScreenDef::default()
    };
    let none = InputValue::Row(None);
    let mut session = ScreenSession::default();
    session.open(4);
    assert_eq!(session.input(&screen, 0).as_ref(), Some(&none));
    assert_eq!(session.inputs(on(&screen)), [Held::Row(None)]);
    for wrong in [InputValue::Row(Some(RowNumber(1))), choice(0)] {
        assert_eq!(session.give(on(&screen), 0, &wrong), Taken::No);
        assert!(!session.set_input(on(&screen), 0, &wrong));
    }
    assert_eq!(session.give(on(&screen), 0, &none), Taken::Same);
    let refused = (none.clone(), Some(InputAnswer::NotAllowed));
    assert_eq!(
        answers(&mut session),
        [
            refused.clone(),
            refused,
            (none, Some(InputAnswer::Accepted))
        ]
    );
    assert_eq!(offered(&screen, &mut session, 0), None);
    assert!(!session.confirm(on(&screen), 0, 0) && !session.confirm(on(&screen), 0, 1));

    // Nor does an input of a few options take a row.
    let (screen, mut session) = opened();
    let row = InputValue::Row(None);
    assert_eq!(session.give(on(&screen), WAY, &row), Taken::No);
}
