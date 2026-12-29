//! Two players, one chest, one stack of 64: whoever the server hears first has it, and a client that leaves at the
//! worst moment neither loses it nor makes a second one, in the world's file and after a restart.
//!
//! The order the server hears them in is set by the test, never left to chance: a client that is not stepped sends and
//! receives nothing. What each player reads comes from its own messages; where the stack is in the end, from the rows
//! of the closed file ([`stored_stacks`]). What happened is kept by the [`Case`] (`docs/specs/playtesting.md`).

use std::cmp::Ordering;

use game_protocol::Container;
use game_voxel::BlockPos;
use serde_json::json;

use crate::items::command;
use crate::slots::here;
use crate::support::pair::{Pair, Who, all_of, floor, place_on, view};
use crate::support::{Case, DEADLINE, Expected, Finding, Place, Stage, stored_stacks};

const CHEST: &str = "mossholm_survival:chest";
const ITEM: &str = "mossholm_survival:iron_ingot";
const STACK: u16 = 64;

/// Who asks for the stack, and whom the server hears first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Order {
    /// One player asks, the other only looks.
    Alone(Who),
    /// The other asks once the server has given the stack to this one, before either is told.
    First(Who),
    /// Both requests are on their way at once.
    Together,
}

/// Whose link is cut without a word, as a cable pulled out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cut {
    Nobody,
    /// Once the server gave it the stack, before it is told.
    Winner,
    /// Once the server refused it.
    Loser,
}

/// Both in game, the chest open before each. `cell`: where it is, `None` in a new world, where the host puts it down with
/// the stack in it.
fn open(case: &mut Case, cell: Option<BlockPos>) -> (Pair<'_>, BlockPos) {
    let mut at = cell;
    let mut pair = Pair::open(case, None, |net| {
        let cell = *at.get_or_insert_with(|| {
            command(net, 1, "give iron_ingot 64");
            let floor = floor(net, 1);
            place_on(net, 0, floor, CHEST)
        });
        vec![cell]
    });
    let chest = at.unwrap();
    for who in Who::BOTH {
        pair.use_container(who, chest, CHEST);
    }
    if cell.is_none() {
        let put = all_of(&pair.net.client, here(0), pair.there(Who::Host, 0));
        pair.send(Who::Host, put);
        pair.until("both see the stack in the chest", |pair| {
            let shown = Who::BOTH.map(|who| pair.shown(who));
            shown == [STACK, STACK] && pair.carried(Who::Host).is_empty()
        });
    }
    (pair, chest)
}

/// Server: how many of the items the host carries, and the guest.
fn held(pair: &mut Pair<'_>) -> [u16; 2] {
    Who::BOTH.map(|who| pair.carries(who, ITEM))
}

/// Ends the case unless the players carry one stack between them, `owner` having it if it is said.
#[track_caller]
fn expect_held(pair: &mut Pair<'_>, when: &str, held: [u16; 2], owner: Option<Who>) {
    let total = held[0].saturating_add(held[1]);
    let shape = match total.cmp(&STACK) {
        Ordering::Less => Some("lost"),
        Ordering::Greater => Some("duplicated"),
        Ordering::Equal => {
            let misplaced = owner.is_some_and(|who| held[who as usize] != STACK);
            misplaced.then_some("misplaced")
        }
    };
    let tick = pair.tick();
    pair.case.note(tick, "server", "holds", &held);
    pair.case.judge(shape.map(|shape| Finding {
        rule: "inventory.carried_total",
        item: ITEM.to_owned(),
        shape,
        when: when.to_owned(),
        expected: json!({ "total": STACK, "owner": owner.map(Who::name) }),
        found: json!({ "host": held[0], "guest": held[1] }),
    }));
}

/// Steps until the server gave the stack, and stops there: who has it, neither client being told yet.
fn given(pair: &mut Pair<'_>) -> Who {
    let deadline = std::time::Instant::now() + DEADLINE;
    pair.case.waits_for(Some("the stack is taken"));
    loop {
        assert!(
            std::time::Instant::now() < deadline,
            "never: the stack is taken"
        );
        // The host's client goes before the server and the guest's after it, so the tick that gives the stack is
        // the last one stepped and both still have to hear of it.
        pair.net.step();
        let held = held(pair);
        let winner = match held.map(|count| count > 0) {
            [false, false] => {
                pair.guest.catch_up(&pair.net);
                continue;
            }
            [true, false] => Who::Host,
            [false, true] => Who::Guest,
            [true, true] => {
                expect_held(pair, "as the server gave it", held, None);
                continue;
            }
        };
        pair.case.waits_for(None);
        let tick = pair.tick();
        pair.case.note(tick, "server", "gave", &winner.name());
        return winner;
    }
}

/// Both ask for the whole stack on what they read before, in that order; the winner.
fn race(pair: &mut Pair<'_>, order: Order, cut: Cut) -> Who {
    pair.case.stage(Stage::Play);
    let asked = Who::BOTH.map(|who| all_of(pair.app(who), pair.there(who, 0), here(0)));
    let wholes = Who::BOTH.map(|who| pair.wholes(who));
    let ask = |pair: &mut Pair<'_>, who: Who| pair.send(who, asked[who as usize].clone());
    match order {
        Order::Alone(who) | Order::First(who) => ask(pair, who),
        Order::Together => {
            // The guest's leaves after the server's tick and the host's before the next: one tick reads both.
            ask(pair, Who::Guest);
            pair.step();
            ask(pair, Who::Host);
        }
    }
    let winner = given(pair);
    let loser = winner.other();
    for who in Who::BOTH {
        assert_eq!(pair.shown(who), STACK, "{who:?} is not told yet");
    }
    if let Order::Alone(who) | Order::First(who) = order {
        assert_eq!(winner, who, "the one the server heard first");
    }
    if cut == Cut::Winner {
        pair.cut(winner);
    }
    if let Order::First(_) = order {
        ask(pair, loser);
    }
    if !matches!(order, Order::Alone(_)) {
        pair.until("the second request is refused", |pair| {
            pair.wholes(loser) > wholes[loser as usize]
        });
    }
    if cut == Cut::Loser {
        pair.cut(loser);
    }
    if cut != Cut::Nobody {
        pair.given_up();
    }
    winner
}

/// Every client still there reads what the server holds, and an empty chest.
fn settle(pair: &mut Pair<'_>) {
    pair.case.stage(Stage::Settle);
    pair.until("each client reads what is", |pair| {
        pair.agree() && pair.present().all(|who| pair.shown(who) == 0)
    });
}

/// The race, then the file, then the same world opened again by both. `test` is the name of the function that asks.
fn play(test: &str, order: Order, cut: Cut) {
    let parameters = json!({ "order": format!("{order:?}"), "cut": format!("{cut:?}") });
    let mut case = Case::new(
        &format!("chest::{test}"),
        "CHEST-01",
        "container.take",
        parameters,
    );
    let (mut pair, cell) = open(&mut case, None);
    let winner = race(&mut pair, order, cut);
    settle(&mut pair);
    if cut == Cut::Winner {
        let told = view(pair.app(winner), Container::Player).slots;
        assert!(told.is_empty(), "cut before it was told: {told:?}");
    } else {
        let held = held(&mut pair);
        expect_held(&mut pair, "before it closed", held, Some(winner));
    }
    let players = pair.players;
    let owner = Place::Player(i64::from(players[winner as usize].get()));
    let all = [Expected {
        item: ITEM,
        total: i64::from(STACK),
        place: Some(owner),
    }];
    pair.close();
    let stored = stored_stacks(&case.world_file());
    case.check_total("once closed", &stored, &all);

    let (mut pair, _) = open(&mut case, Some(cell));
    assert_eq!(pair.players, players, "the same two players");
    settle(&mut pair);
    let held = held(&mut pair);
    expect_held(&mut pair, "opened again", held, Some(winner));
    pair.close();
    let stored = stored_stacks(&case.world_file());
    case.check_total("opened and closed again", &stored, &all);
}

/// Nobody else asks: what the other player sees goes all the same.
#[test]
fn a_stack_taken_alone_leaves_the_chest_of_both() {
    play(
        "a_stack_taken_alone_leaves_the_chest_of_both",
        Order::Alone(Who::Guest),
        Cut::Nobody,
    );
}

#[test]
fn the_first_heard_has_the_stack_when_it_is_the_host() {
    play(
        "the_first_heard_has_the_stack_when_it_is_the_host",
        Order::First(Who::Host),
        Cut::Nobody,
    );
}

#[test]
fn the_first_heard_has_the_stack_when_it_is_the_guest() {
    play(
        "the_first_heard_has_the_stack_when_it_is_the_guest",
        Order::First(Who::Guest),
        Cut::Nobody,
    );
}

#[test]
fn two_requests_at_once_give_one_stack() {
    play(
        "two_requests_at_once_give_one_stack",
        Order::Together,
        Cut::Nobody,
    );
}

/// The server gave it, its client never knew: it is there when the player comes back.
#[test]
fn a_host_cut_off_before_it_is_told_keeps_what_it_took() {
    play(
        "a_host_cut_off_before_it_is_told_keeps_what_it_took",
        Order::First(Who::Host),
        Cut::Winner,
    );
}

#[test]
fn a_guest_cut_off_before_it_is_told_keeps_what_it_took() {
    play(
        "a_guest_cut_off_before_it_is_told_keeps_what_it_took",
        Order::First(Who::Guest),
        Cut::Winner,
    );
}

#[test]
fn a_guest_refused_then_cut_off_takes_nothing_with_it() {
    play(
        "a_guest_refused_then_cut_off_takes_nothing_with_it",
        Order::First(Who::Host),
        Cut::Loser,
    );
}

#[test]
fn a_host_refused_then_cut_off_takes_nothing_with_it() {
    play(
        "a_host_refused_then_cut_off_takes_nothing_with_it",
        Order::First(Who::Guest),
        Cut::Loser,
    );
}
