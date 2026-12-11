//! The stop rule. The listeners themselves need a real console or signal: checked by hand
//! (the checklist in `docs/ROADMAP.md`, step S4b-8).

use super::{StopAction, StopPolicy, StopSignal};

const ALL: [StopSignal; 7] = [
    StopSignal::Interrupt,
    StopSignal::Break,
    StopSignal::ConsoleClosed,
    StopSignal::Logoff,
    StopSignal::Shutdown,
    StopSignal::Terminate,
    StopSignal::Hangup,
];

#[test]
fn the_first_request_of_any_kind_stops_cleanly() {
    for signal in ALL {
        assert_eq!(
            StopPolicy::default().on(signal),
            StopAction::Stop,
            "{signal}"
        );
    }
}

#[test]
fn only_a_second_interactive_request_quits_at_once() {
    for first in ALL {
        for second in ALL {
            let mut policy = StopPolicy::default();
            policy.on(first);
            let expected = if second.interactive() {
                StopAction::ForceExit
            } else {
                StopAction::AlreadyStopping
            };
            assert_eq!(policy.on(second), expected, "{first} then {second}");
        }
    }
}

#[test]
fn ctrl_c_and_ctrl_break_are_the_interactive_ones() {
    let interactive: Vec<_> = ALL.into_iter().filter(|s| s.interactive()).collect();
    assert_eq!(interactive, [StopSignal::Interrupt, StopSignal::Break]);
}

#[test]
fn the_dispatch_stops_once_then_quits_only_on_an_interactive_request() {
    use std::cell::Cell;

    use super::{FORCED_EXIT_CODE, dispatch};

    let calls = Cell::new(0);
    let mut on_stop = Some(|| calls.set(calls.get() + 1));
    let mut policy = StopPolicy::default();
    assert_eq!(
        dispatch(&mut policy, StopSignal::ConsoleClosed, &mut on_stop),
        None
    );
    assert_eq!(calls.get(), 1);
    assert_eq!(
        dispatch(&mut policy, StopSignal::Terminate, &mut on_stop),
        None
    );
    assert_eq!(
        dispatch(&mut policy, StopSignal::Interrupt, &mut on_stop),
        Some(FORCED_EXIT_CODE)
    );
    assert_eq!(calls.get(), 1, "on_stop runs once");
}
