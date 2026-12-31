use game_content::screens::{ConfirmDef, InputDef, InputKind, ListDef, ValueDef, ValueKind};

use super::*;

const WAY: u8 = 0;
/// The place of the action `go`, after `leave`.
const GO: u8 = 1;

/// It asks for a way, and commits to it and to its length.
fn asked() -> Asked {
    let names = |names: &[&str]| {
        names
            .iter()
            .map(|&name| name.to_owned())
            .collect::<Vec<_>>()
    };
    Asked::new(&ScreenDef {
        values: vec![ValueDef {
            name: "length".to_owned(),
            kind: ValueKind::Number { min: 0, max: 9 },
        }],
        actions: names(&["leave", "go"]),
        inputs: vec![InputDef {
            name: "way".to_owned(),
            kind: InputKind::Choice {
                options: names(&["left", "right", "back"]),
                start: None,
            },
            reasons: names(&["shut"]),
        }],
        confirms: vec![ConfirmDef {
            action: "go".to_owned(),
            of: names(&["way", "length"]),
        }],
        ..ScreenDef::default()
    })
}

fn told(asked: &mut Asked, now: u8, answer: Option<InputAnswer>) {
    assert!(asked.told(WAY, &InputValue::Choice(now), answer, |_, _| None));
}

fn made(asked: &Asked) -> u8 {
    asked.shown(WAY).expect("the input").0
}

#[test]
fn a_choice_shows_at_once_and_is_sent_once() {
    let mut asked = asked();
    asked.choose(WAY, 0);
    assert!(!asked.has_unsent(), "it is made already");
    asked.choose(WAY, 2);
    assert_eq!(made(&asked), 2);
    assert!(asked.holds("way.waiting"));
    assert_eq!(asked.take_unsent(), [(WAY, InputValue::Choice(2))]);
    assert_eq!(asked.take_unsent(), []);
    told(&mut asked, 2, Some(InputAnswer::Accepted));
    assert_eq!(made(&asked), 2);
    assert!(!asked.holds("way.waiting") && !asked.has_unsent());
}

/// Those made while one is on its way: the last is sent, once that one is answered, whatever the answer.
#[test]
fn the_last_of_quick_choices_is_sent_after_the_first() {
    for answer in [InputAnswer::Accepted, InputAnswer::TooFast] {
        let mut asked = asked();
        asked.choose(WAY, 1);
        assert_eq!(asked.take_unsent(), [(WAY, InputValue::Choice(1))]);
        asked.choose(WAY, 0);
        asked.choose(WAY, 2);
        assert!(!asked.has_unsent());
        let held = u8::from(answer == InputAnswer::Accepted);
        told(&mut asked, held, Some(answer));
        assert_eq!(made(&asked), 2, "never back to what is behind");
        assert!(!asked.holds("way.refused"));
        assert_eq!(asked.take_unsent(), [(WAY, InputValue::Choice(2))]);
        told(&mut asked, 2, Some(InputAnswer::Accepted));
        assert!(!asked.has_unsent());
    }
    // Two in one frame, before anything is sent: the last alone.
    let mut asked = asked();
    asked.choose(WAY, 1);
    asked.choose(WAY, 2);
    assert_eq!(asked.take_unsent(), [(WAY, InputValue::Choice(2))]);
}

#[test]
fn a_refused_choice_goes_back_and_says_why() {
    let why = |answer, refused: bool| {
        let mut asked = asked();
        asked.choose(WAY, 1);
        asked.take_unsent();
        if refused {
            asked.refuse(WAY, 1, Some(0));
        }
        told(&mut asked, 0, Some(answer));
        assert_eq!(made(&asked), 0);
        assert!(asked.holds("way.refused"));
        let said = asked.said("way.why");
        let said = match said {
            Some(Said::Of(input, word)) => format!("{input}.{word}"),
            Some(Said::Engine(key)) => key.to_owned(),
            other => panic!("{other:?}"),
        };
        asked.choose(WAY, 2);
        assert!(!asked.holds("way.refused"), "another is made");
        assert_eq!(asked.said("way.why"), Some(Said::Nothing));
        said
    };
    assert_eq!(why(InputAnswer::NotAllowed, true), "way.shut");
    let engine = "mossholm.screen.not_allowed";
    assert_eq!(why(InputAnswer::NotAllowed, false), engine);
    assert_eq!(why(InputAnswer::TooFast, false), "mossholm.screen.too_fast");
    assert_eq!(why(InputAnswer::Dead, false), "mossholm.screen.dead");
}

/// What a script sets is shown and sends nothing, but not over a choice on its way.
#[test]
fn what_the_server_sets_is_no_choice_of_the_player() {
    let mut asked = asked();
    told(&mut asked, 1, None);
    assert_eq!(made(&asked), 1);
    assert!(!asked.has_unsent());
    asked.choose(WAY, 2);
    asked.take_unsent();
    told(&mut asked, 0, None);
    assert_eq!(made(&asked), 2);
    told(&mut asked, 2, Some(InputAnswer::Accepted));
    told(&mut asked, 0, None);
    assert_eq!(made(&asked), 0, "set after it was taken");
    assert!(
        !asked.told(1, &InputValue::Choice(0), None, |_, _| None),
        "no such input"
    );
}

#[test]
fn an_option_refused_is_not_chosen() {
    let mut asked = asked();
    assert!(asked.refuse(WAY, 1, Some(0)));
    asked.choose(WAY, 1);
    assert_eq!(asked.shown(WAY), Some((0, vec![(1, "shut")])));
    assert!(asked.refuse(WAY, 1, None));
    asked.choose(WAY, 1);
    assert_eq!(made(&asked), 1);
}

#[test]
fn an_action_is_pressed_once_for_each_offer() {
    let mut asked = asked();
    assert!(asked.commits("go") && !asked.commits("leave"));
    assert!(asked.is_ready("leave"), "nothing holds it back");
    assert!(asked.holds("go.due"));
    assert_eq!(asked.press("go"), None);
    assert!(asked.offered(GO, Some(3)));
    assert!(asked.holds("go.ready") && asked.is_ready("go"));
    assert_eq!(asked.press("go"), Some(3));
    assert!(asked.holds("go.sent"));
    assert_eq!(asked.press("go"), None, "a second click");
    // Taken: the price is being worked out again.
    asked.offered(GO, None);
    assert!(asked.holds("go.due"));
    asked.offered(GO, Some(4));
    assert!(asked.holds("go.ready"), "it follows from the press");
    // Not taken, and the offer is as it was.
    assert_eq!(asked.press("go"), Some(4));
    asked.offered(GO, Some(4));
    assert!(asked.holds("go.ready"));
    assert!(!asked.offered(0, Some(5)), "`leave` commits to nothing");
}

/// Between a choice and its answer the offer there is stands for the choice before.
#[test]
fn a_choice_holds_the_action_back_until_its_own_offer() {
    let mut asked = asked();
    asked.offered(GO, Some(1));
    asked.choose(WAY, 1);
    assert!(asked.holds("go.due"));
    asked.take_unsent();
    told(&mut asked, 1, Some(InputAnswer::Accepted));
    asked.offered(GO, None);
    assert!(asked.holds("go.due"));
    asked.offered(GO, Some(2));
    assert!(asked.holds("go.ready"), "the player asked for it");
}

/// A price that moves by itself holds the button back for a moment, under the finger about to press it.
#[test]
fn an_offer_that_changes_by_itself_waits() {
    let mut asked = asked();
    asked.offered(GO, Some(1));
    asked.offered(GO, Some(2));
    assert!(asked.holds("go.changed") && asked.runs());
    assert_eq!(asked.press("go"), None);
    asked.run(HOLD / 2.0);
    assert!(asked.holds("go.changed"));
    asked.run(HOLD);
    assert!(asked.holds("go.ready") && !asked.runs());
    assert_eq!(asked.press("go"), Some(2));
}

/// The price moved as the player pressed: what comes is no answer to a price it read, and a second click does not take it.
#[test]
fn an_offer_that_crosses_the_press_waits() {
    let mut asked = asked();
    asked.offered(GO, Some(1));
    assert_eq!(asked.press("go"), Some(1));
    asked.offered(GO, Some(2));
    assert!(asked.holds("go.changed"));
    assert_eq!(asked.press("go"), None, "the second of two clicks");
    // The answer to the press, which was refused.
    asked.offered(GO, Some(2));
    assert!(asked.holds("go.changed"));
    asked.run(HOLD);
    assert_eq!(asked.press("go"), Some(2));
}

/// A choice that is not taken brings no offer: one that comes later is a price that moved by itself.
#[test]
fn a_choice_that_came_to_nothing_excuses_no_later_offer() {
    for answer in [
        InputAnswer::TooFast,
        InputAnswer::NotAllowed,
        InputAnswer::Dead,
    ] {
        let mut asked = asked();
        asked.offered(GO, Some(1));
        asked.choose(WAY, 1);
        asked.take_unsent();
        told(&mut asked, 0, Some(answer));
        assert!(asked.holds("go.ready"), "the same offer as before");
        asked.offered(GO, Some(2));
        assert!(asked.holds("go.changed"));
    }
    // It moved while the choice was on its way: known once the choice is refused.
    let mut asked = asked();
    asked.offered(GO, Some(1));
    asked.choose(WAY, 1);
    asked.take_unsent();
    asked.offered(GO, Some(2));
    assert!(asked.holds("go.due"));
    told(&mut asked, 0, Some(InputAnswer::TooFast));
    assert!(asked.holds("go.changed"));
}

/// The offer of the first does not pass for that of the second, which the player waits for.
#[test]
fn the_offer_of_the_last_of_quick_choices_is_ready_at_once() {
    let mut asked = asked();
    asked.offered(GO, Some(1));
    asked.choose(WAY, 1);
    asked.take_unsent();
    asked.choose(WAY, 2);
    told(&mut asked, 1, Some(InputAnswer::Accepted));
    asked.take_unsent();
    asked.offered(GO, Some(2));
    assert!(asked.holds("go.due"));
    told(&mut asked, 2, Some(InputAnswer::Accepted));
    asked.offered(GO, None);
    asked.offered(GO, Some(3));
    assert!(asked.holds("go.ready"));
}

#[test]
fn a_screen_without_a_server_answers_itself() {
    let mut asked = asked();
    asked.play_alone();
    let first = asked.press("go").expect("an offer");
    asked.choose(WAY, 2);
    asked.play_alone();
    asked.run(HOLD);
    assert_eq!(made(&asked), 2);
    assert_ne!(asked.press("go").expect("another"), first);
}

/// The place of the list `offers`, after another.
const OFFERS: u8 = 1;

/// It asks for a row of a list, and commits to it.
fn asked_for_a_row() -> Asked {
    let list = |name: &str| ListDef {
        name: name.to_owned(),
        columns: Vec::new(),
        reasons: vec!["sold_out".to_owned()],
        search: Vec::new(),
        orders: Vec::new(),
    };
    Asked::new(&ScreenDef {
        actions: vec!["leave".to_owned(), "go".to_owned()],
        inputs: vec![InputDef {
            name: "offer".to_owned(),
            kind: InputKind::Row {
                of: "offers".to_owned(),
            },
            reasons: Vec::new(),
        }],
        confirms: vec![ConfirmDef {
            action: "go".to_owned(),
            of: vec!["offer".to_owned()],
        }],
        lists: vec![list("others"), list("offers")],
        ..ScreenDef::default()
    })
}

/// A value of another kind than the input's is of none.
#[test]
fn an_input_is_told_what_is_of_its_kind() {
    let mut choice = asked();
    assert!(!choice.told(WAY, &InputValue::Row(None), None, |_, _| None));
    assert_eq!(made(&choice), 0);
    let mut row = asked_for_a_row();
    assert!(!row.told(0, &InputValue::Choice(0), None, |_, _| None));
    assert!(row.told(0, &InputValue::Row(None), None, |_, _| None));
    assert_eq!(row.row_of(OFFERS), None);
    row.choose(0, 0);
    assert!(!row.holds("offer.waiting") && !row.has_unsent());
}

/// A row is chosen as an option is: shown at once, sent once, given back when it is refused, with the reason of its list.
#[test]
fn a_row_is_chosen_as_an_option_is() {
    let (bread, cheese) = (RowNumber(7), RowNumber(9));
    let mut asked = asked_for_a_row();
    asked.choose_row(0, bread);
    assert!(!asked.has_unsent(), "nothing is asked of that list");
    asked.choose_row(OFFERS, bread);
    assert_eq!(asked.row_of(OFFERS), Some(bread));
    assert_eq!(asked.row_of(0), None);
    assert!(asked.holds("offer.waiting"));
    assert_eq!(asked.take_unsent(), [(0, InputValue::Row(Some(bread)))]);
    let taken = InputValue::Row(Some(bread));
    assert!(asked.told(0, &taken, Some(InputAnswer::Accepted), |_, _| None));
    assert!(asked.offered(1, Some(1)));
    assert!(asked.is_ready("go"));

    asked.choose_row(OFFERS, cheese);
    assert!(!asked.is_ready("go"), "that offer is of the other row");
    asked.take_unsent();
    let refused = |list: u8, row: RowNumber| (list == OFFERS && row == cheese).then_some(0);
    assert!(asked.told(0, &taken, Some(InputAnswer::NotAllowed), refused));
    assert_eq!(asked.row_of(OFFERS), Some(bread), "as before");
    let why = Said::Of("offers", "sold_out".to_owned());
    assert_eq!(asked.said("offer.why"), Some(why));
    // The row went, or its list: none is chosen, and nothing is said of it.
    assert!(asked.told(0, &InputValue::Row(None), None, |_, _| None));
    assert_eq!(asked.row_of(OFFERS), None);
    assert!(!asked.holds("offer.refused"));
}

/// A choice refused and a press for another offer count, once each; what is accepted, or set by the server, does not.
#[test]
fn what_is_refused_is_counted_once() {
    let mut asked = asked();
    asked.choose(WAY, 1);
    asked.take_unsent();
    told(&mut asked, 0, Some(InputAnswer::NotAllowed));
    assert_eq!(asked.refusals(), 1);
    told(&mut asked, 2, None);
    asked.choose(WAY, 1);
    asked.take_unsent();
    told(&mut asked, 1, Some(InputAnswer::Accepted));
    assert!(asked.offered(GO, Some(7)));
    assert_eq!(asked.press("go"), Some(7));
    assert!(asked.offered(GO, Some(8)));
    assert_eq!(asked.refusals(), 2);
    asked.run(HOLD);
    assert_eq!(asked.press("go"), Some(8));
    // Taken: there is no offer until the next.
    assert!(asked.offered(GO, None));
    assert!(asked.offered(GO, Some(9)));
    assert_eq!(asked.refusals(), 2);
}

/// Heard once for each, whatever else the screen's state does, and not for those of the screen before.
#[test]
fn a_refusal_is_told_once() {
    use bevy::prelude::*;

    use super::super::inputs::tell_refusals;
    use super::super::state::ScreenState;

    #[derive(Resource, Default)]
    struct Heard(usize);
    let mut app = App::new();
    app.init_resource::<Heard>()
        .add_systems(Update, tell_refusals)
        .add_observer(
            |_: On<'_, '_, crate::ui::Refused>, mut heard: ResMut<'_, Heard>| heard.0 += 1,
        );
    let screen = |refusals: u32| {
        let mut state = ScreenState::default();
        state.asked.refusals = refusals;
        state
    };
    let heard = |app: &mut App| {
        app.update();
        app.world().resource::<Heard>().0
    };
    let root = app.world_mut().spawn(screen(0)).id();
    assert_eq!(heard(&mut app), 0);
    let refuse = |app: &mut App, refusals| {
        let mut state = app.world_mut().get_mut::<ScreenState>(root).unwrap();
        state.asked.refusals = refusals;
    };
    refuse(&mut app, 1);
    assert_eq!(heard(&mut app), 1);
    refuse(&mut app, 1);
    assert_eq!(heard(&mut app), 1);
    refuse(&mut app, 2);
    assert_eq!(heard(&mut app), 2);
    app.world_mut().despawn(root);
    app.world_mut().spawn(screen(0));
    assert_eq!(heard(&mut app), 2);
}
