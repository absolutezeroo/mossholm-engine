//! What is kept of what blocks decide: nothing unless somebody watches, never more than its bounds,
//! the rule and the source of each decision, and the same world with and without a watcher.

use game_voxel::ChunkStorage;
use proptest::prelude::*;

use super::super::pushes::StoppedBy;
use super::super::signals::Asks;
use super::*;
use crate::edit::test_game::{Game, at, body, notes};

const BLOCKS: [(&str, &str); 13] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    (
        "anchor.ron",
        "(color: (1, 1, 1), components: [push(reaction: stays)])",
    ),
    (
        // Answers a rock beside it, once.
        "eye.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [interact(action: use), responds(rules: [
            (on: [pressed], do: [change(property: \"on\", action: toggle)]),
            (on: [beside()], when: { \"on\": false }, if: beside(blocks: [\"mossholm:rock\"]),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // Answers itself for ever.
        "flip.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [changed], do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        "gate.ron",
        "(color: (1, 1, 1), properties: { \"open\": bool, \"powered\": bool }, components: [
            multi_cell(cells: [(0, 1, 0)]),
            signal(reads: [(remembers: \"powered\",
                rises: [change(property: \"open\", action: set(value: \"true\"))],
                falls: [change(property: \"open\", action: set(value: \"false\"))])])])",
    ),
    (
        "heavy.ron",
        "(color: (1, 1, 1), components: [push(weight: 5)])",
    ),
    (
        "lamp.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            signal(reads: [(remembers: \"on\")])])",
    ),
    (
        "press.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            orientable(family: facing), pushes(when: { \"on\": true })])",
    ),
    ("rock.ron", "(color: (1, 1, 1))"),
    (
        "strict.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            signal(reads: [(remembers: \"on\", at_least: 10)])])",
    ),
    (
        "switch.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            signal(gives: [(when: { \"on\": true }, level: 15)])])",
    ),
    (
        "weak.ron",
        "(color: (1, 1, 1), components: [signal(gives: [(level: 5)])])",
    ),
    (
        "wire.ron",
        "(color: (1, 1, 1), opaque: false, properties: { \"power\": int(0, 15) }, components: [
            signal(carries: (shows: \"power\")), shape(collision: empty)])",
    ),
];

const WHO: Watcher = Watcher::Host;
const MIDDLE: BlockPos = BlockPos::new(8, 8, 8);

/// One chunk and those around it, all of air, watched around [`MIDDLE`] or not.
fn game(watched: bool) -> Game {
    let mut game = Game::of(&BLOCKS);
    for (x, y, z) in (0..27).map(|i| (i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1)) {
        game.load(ChunkPos::new(x, y, z), ChunkStorage::default());
    }
    if watched {
        assert!(game.trace.watch(WHO, MIDDLE, game.now));
    }
    game
}

/// The entries of the block whose first cell is `pos`, the oldest first.
fn entries(game: &Game, pos: BlockPos) -> Vec<Entry> {
    let kept = game.trace.entries(WHO);
    kept.filter(|entry| entry.note.at == pos).cloned().collect()
}

fn last(game: &Game, pos: BlockPos) -> Entry {
    entries(game, pos).pop().expect("an entry there")
}

/// The last of them that made something of the block.
fn acted(game: &Game, pos: BlockPos) -> Entry {
    let mut kept = entries(game, pos);
    kept.retain(|entry| entry.note.outcome.acts());
    kept.pop().expect("it did something")
}

/// The entry numbered so.
fn numbered(game: &Game, number: Option<u64>) -> Entry {
    let mut kept = game.trace.entries(WHO);
    let found = kept.find(|entry| Some(entry.number) == number);
    found.expect("followed by one kept").clone()
}

/// A note of a block at `pos`, unlike the one before it at the same place.
fn note(game: &Game, pos: BlockPos, tells: u16) -> Note {
    let rock = game.id("rock");
    Note::new(
        &game.registry,
        (pos, rock),
        Cause::Other,
        Outcome::Unmet(vec![tells]),
    )
}

/// The trace after the frame of `now` noted `list`.
fn told(trace: &mut MechanismTrace, now: u32, list: Vec<Note>) {
    let mut notes = Notes::default();
    notes.follow(trace);
    list.into_iter().for_each(|note| notes.add(note));
    trace.take(&mut notes, now);
}

#[test]
fn nothing_is_kept_where_nobody_watches() {
    let mut game = game(false);
    let lamp = at(9, 8, 8);
    game.set(lamp, "lamp");
    let frame = game.tick(&[(MIDDLE, "switch[on=true]")]);
    let kept = notes(&frame);
    assert!(!kept.is_on() && !kept.watches(MIDDLE));
    assert!(kept.list.is_empty() && kept.said.is_empty());
    game.settle();
    assert_eq!(game.value(lamp, "on"), 1);
    assert_eq!(game.trace.entries(WHO).count(), 0);
    // Watched, but far from there.
    let far = at(MIDDLE.x + WATCHED_HALF + 2, 8, 8);
    assert!(game.trace.watch(WHO, far, game.now));
    game.tick(&[(MIDDLE, "switch[on=false]")]);
    game.settle();
    assert_eq!(game.trace.entries(WHO).count(), 0);
}

#[test]
fn a_box_is_thirty_two_cells_a_side_and_moves_only_when_left() {
    let mut trace = MechanismTrace::default();
    let watched = |trace: &MechanismTrace, pos| {
        let mut notes = Notes::default();
        notes.follow(trace);
        notes.watches(pos)
    };
    assert!(trace.watch(WHO, at(0, 0, 0), 0));
    assert!(watched(&trace, at(-16, 15, 0)) && watched(&trace, at(15, -16, 15)));
    assert!(!watched(&trace, at(16, 0, 0)) && !watched(&trace, at(0, -17, 0)));
    // Well inside: it stays, and what is on its other side is still watched.
    assert!(trace.watch(WHO, at(7, 0, 0), 1));
    assert!(watched(&trace, at(-16, 0, 0)));
    assert!(trace.watch(WHO, at(8, 0, 0), 2));
    assert!(!watched(&trace, at(-16, 0, 0)) && watched(&trace, at(23, 0, 0)));
    // The ends of the numbers do not wrap.
    assert!(trace.watch(WHO, at(i32::MAX, i32::MIN, 0), 3));
    assert!(!watched(&trace, at(i32::MIN, i32::MIN, 0)));
}

#[test]
fn four_watch_at_most_and_one_who_asks_no_more_leaves() {
    let mut trace = MechanismTrace::default();
    let player = |id| Watcher::Player(PlayerId::new(id).unwrap());
    let four = [WHO, Watcher::Console, player(1), player(2)];
    for who in four {
        assert!(trace.watch(who, MIDDLE, 0));
    }
    assert!(!trace.watch(player(3), MIDDLE, 0));
    assert!(trace.watch(player(2), MIDDLE, 0), "it has its place");
    trace.leave(Watcher::Console);
    assert!(trace.watch(player(3), MIDDLE, 10));
    // Those who asked at 0 are gone a tick after their time; the last keeps its own.
    assert!(!trace.watch(player(4), MIDDLE, WATCH_TICKS));
    assert!(trace.watch(player(4), MIDDLE, WATCH_TICKS + 1));
    assert_eq!(trace.watches.len(), 2);
    // Without anybody asking, too.
    told(&mut trace, 3 * WATCH_TICKS, Vec::new());
    assert!(trace.watches.is_empty());
}

#[test]
fn the_oldest_entries_go_first_and_are_counted() {
    let mut game = game(true);
    let most = u16::try_from(MAX_ENTRIES).unwrap();
    for tells in 0..most + 3 {
        let one = note(&game, MIDDLE, tells);
        told(&mut game.trace, game.now, vec![one]);
    }
    assert_eq!(game.trace.entries(WHO).count(), MAX_ENTRIES);
    assert_eq!(game.trace.lost(WHO), 3);
    let first = game.trace.entries(WHO).next().unwrap();
    assert_eq!(first.note.outcome, Outcome::Unmet(vec![3]));
    // More in one tick than are noted: the rest is counted as well.
    let one = note(&game, MIDDLE, 0);
    let storm = vec![one; MAX_NOTES + 5];
    told(&mut game.trace, game.now, storm);
    assert_eq!(game.trace.lost(WHO), 3 + 1 + 5);
}

#[test]
fn what_a_block_decides_again_and_again_is_one_entry() {
    let mut game = game(true);
    let (one, other) = (note(&game, MIDDLE, 0), note(&game, at(9, 8, 8), 0));
    // Another block's between them changes nothing to it.
    for now in 1..=3 {
        told(&mut game.trace, now, vec![one.clone(), other.clone()]);
    }
    let kept = entries(&game, MIDDLE);
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].times, kept[0].tick), (3, 3));
    let differs = note(&game, MIDDLE, 1);
    told(&mut game.trace, 4, vec![differs, one]);
    assert_eq!(entries(&game, MIDDLE).len(), 3, "not in a row");
}

/// A switch, a wire and a gate of two cells: whichever cell hears it, one entry at the gate's first,
/// which names the switch and not the wire, when it opens and when it closes.
#[test]
fn a_signal_is_followed_to_what_gives_it() {
    let mut game = game(true);
    let (switch, gate) = (at(4, 8, 8), at(8, 7, 8));
    for x in 5..8 {
        game.set(at(x, 8, 8), "wire");
    }
    game.set(gate, "gate[part=0]");
    game.set(at(8, 8, 8), "gate[part=1]");

    game.tick(&[(switch, "switch[on=true]")]);
    game.settle();
    assert_eq!(game.value(gate, "open"), 1);
    let opened = acted(&game, gate);
    let Cause::Signal(comes) = opened.note.cause else {
        panic!("{opened:?}");
    };
    assert_eq!((comes.level, comes.from), (13, Some(switch)));
    assert_eq!(comes.asks, Asks::AtLeast(1));
    assert_eq!(
        opened.note.outcome,
        Outcome::Became(game.world.block(gate).unwrap())
    );
    assert_eq!(numbered(&game, opened.follows).note.at, switch);
    assert_eq!(last(&game, gate), opened, "right since: not said again");
    assert!(entries(&game, at(8, 8, 8)).is_empty(), "by its first cell");
    assert!(
        entries(&game, at(6, 8, 8)).is_empty(),
        "a wire says nothing"
    );

    // Nothing comes any more: it follows from what gave it before.
    game.tick(&[(switch, "switch[on=false]")]);
    game.settle();
    let closed = acted(&game, gate);
    assert!(matches!(
        closed.note.cause,
        Cause::Signal(Comes {
            level: 0,
            from: None,
            ..
        })
    ));
    let source = numbered(&game, closed.follows);
    assert_eq!(source.note.at, switch);
    assert_eq!(
        source.note.outcome,
        Outcome::Became(game.id("switch[on=false]"))
    );
}

#[test]
fn a_signal_too_weak_says_what_is_asked() {
    let mut game = game(true);
    game.set(MIDDLE, "strict");
    game.tick(&[(at(9, 8, 8), "weak")]);
    game.settle();
    let entry = last(&game, MIDDLE);
    let comes = Comes {
        level: 5,
        from: Some(at(9, 8, 8)),
        asks: Asks::AtLeast(10),
    };
    assert_eq!(entry.note.cause, Cause::Signal(comes));
    assert_eq!(entry.note.outcome, Outcome::Right);
}

/// The rule that answers is named by its place in the file, with those whose test was not met.
#[test]
fn a_rule_is_named_met_or_not() {
    let mut game = game(true);
    game.set(MIDDLE, "eye");
    game.tick(&[(at(9, 8, 8), "anchor")]);
    game.settle();
    let unmet = last(&game, MIDDLE);
    assert!(matches!(unmet.note.cause, Cause::Event(Event::Beside(_))));
    assert_eq!(unmet.note.outcome, Outcome::Unmet(vec![1]));
    assert_eq!(unmet.note.rule, None);
    // It follows from what changed beside it.
    assert_eq!(numbered(&game, unmet.follows).note.at, at(9, 8, 8));

    game.tick(&[(at(7, 8, 8), "rock")]);
    game.settle();
    let became = Outcome::Became(game.id("eye[on=true]"));
    let kept = entries(&game, MIDDLE);
    let met = kept.iter().find(|entry| entry.note.outcome == became);
    assert_eq!(met.expect("it answered").note.rule, Some(1));

    // On, it has no rule for that.
    let around = Around {
        world: &game.world,
        registry: &game.registry,
        sky: &game.sky,
        bodies: &[],
        now: game.now,
    };
    let rules = &game.updates.responses.rules;
    let signals = &game.updates.signals.rules;
    let event = Event::Beside(game_voxel::Face::PosX);
    let none = Note::of(around, (rules, signals), MIDDLE, event).unwrap();
    assert_eq!((none.rule, none.outcome), (None, Outcome::NoRule));
    assert_eq!(
        Note::of(around, (rules, signals), at(999, 0, 0), event),
        None
    );
}

#[test]
fn a_push_says_what_stops_it_and_who_is_in_the_way() {
    let mover = at(4, 8, 8);
    for (row, why, stop) in [
        (["rock", "anchor", "air", "air"], StoppedBy::Stays, 6),
        (["heavy", "heavy", "heavy", "heavy"], StoppedBy::Weight, 0),
    ] {
        let mut game = game(true);
        for (x, name) in (5..).zip(row) {
            game.set(at(x, 8, 8), name);
        }
        game.tick(&[(mover, "press[facing=east,on=true]")]);
        game.settle();
        let Outcome::Stopped(by) = last(&game, mover).note.outcome else {
            panic!("{:?}", last(&game, mover));
        };
        assert_eq!(by.why, why);
        if stop > 0 {
            assert_eq!(by.at, at(stop, 8, 8));
        }
    }

    let mut game = game(true);
    game.set(at(5, 8, 8), "rock");
    game.bodies = vec![body(at(6, 8, 8))];
    game.tick(&[(mover, "press[facing=east,on=true]")]);
    game.ticks(5);
    let waits = last(&game, mover);
    assert_eq!(waits.note.outcome, Outcome::PutOff(Hindrance::Body));
    assert!(waits.times > 1, "each try, one entry");
    game.bodies.clear();
    game.settle();
    let kept = entries(&game, mover);
    let moved = |entry: &Entry| {
        matches!(
            entry.note.outcome,
            Outcome::Pushed {
                moved: 1,
                broken: 0,
                without: None
            }
        )
    };
    let pushed = kept.iter().find(|entry| moved(entry));
    let pushed = pushed.unwrap_or_else(|| panic!("{kept:?}"));
    // The block it moved says by whom.
    let came = last(&game, at(6, 8, 8));
    assert_eq!(came.note.cause, Cause::Moved);
    assert_eq!(came.note.outcome, Outcome::Became(game.id("rock")));
    assert_eq!(came.follows, Some(pushed.number));
}

#[test]
fn a_chain_without_end_says_where_it_was_stopped() {
    let mut game = game(true);
    game.responses.max_chain = 3;
    game.tick(&[(MIDDLE, "flip")]);
    game.ticks(10);
    let ended = last(&game, MIDDLE);
    assert_eq!(
        (ended.note.cause, ended.note.outcome),
        (Cause::Chain, Outcome::Ended)
    );
    assert!(game.updates.responses.take_ended().is_empty(), "said once");
}

proptest! {
    /// Watching changes nothing: the same records at each tick, and the same world.
    #[test]
    fn a_world_is_the_same_with_and_without_a_watcher(
        steps in prop::collection::vec(
            ((6..10_i32, 7..9_i32, 7..9_i32), 0..12_usize, 0..4_usize),
            1..24,
        ),
        stands in prop::option::of((6..10_i32, 7..9_i32, 7..9_i32)),
    ) {
        const WRITES: [&str; 12] = [
            "air", "anchor", "eye", "flip", "lamp", "press[facing=east,on=true]", "rock",
            "strict", "switch[on=true]", "switch[on=false]", "weak", "wire",
        ];
        let mut games = [game(false), game(true)];
        for one in &mut games {
            one.responses.max_chain = 8;
            one.bodies = stands.map(|(x, y, z)| body(at(x, y, z))).into_iter().collect();
        }
        for ((x, y, z), name, ticks) in steps {
            let writes = [(at(x, y, z), WRITES[name])];
            for tick in 0..=ticks {
                let writes = if tick == 0 { &writes[..] } else { &[] };
                let [unseen, seen] = games.each_mut().map(|game| {
                    let frame = game.tick(writes);
                    frame.records().copied().collect::<Vec<_>>()
                });
                prop_assert_eq!(unseen, seen);
            }
        }
        let [unseen, seen] = &games;
        for (x, y, z) in (0..6 * 4 * 4).map(|i| (5 + i % 6, 6 + i / 6 % 4, 6 + i / 24)) {
            prop_assert_eq!(unseen.world.cell(at(x, y, z)), seen.world.cell(at(x, y, z)));
        }
        prop_assert!(unseen.trace.entries(WHO).next().is_none());
    }
}
