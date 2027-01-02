//! What a block is said to have done, in words, and to whom it is told.

use crate::realm::{Main, MainState as _, RealmBlocks};
use std::sync::{Arc, Mutex};

use bevy::ecs::system::RunSystemOnce;
use game_voxel::ChunkStorage;

use super::*;
use crate::edit::test_game::{Game, at};
use crate::mechanisms::trace::Watcher;

const BLOCKS: [(&str, &str); 6] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    (
        "anchor.ron",
        "(color: (1, 1, 1), components: [push(reaction: stays)])",
    ),
    (
        "eye.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [beside()], when: { \"on\": false }, if: beside(blocks: [\"mossholm:rock\"]),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        "press.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool, \"powered\": bool }, components: [
            orientable(family: facing), pushes(when: { \"on\": true }),
            signal(reads: [(remembers: \"powered\",
                rises: [change(property: \"on\", action: set(value: \"true\"))],
                falls: [change(property: \"on\", action: set(value: \"false\"))])])])",
    ),
    ("rock.ron", "(color: (1, 1, 1))"),
    (
        "switch.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            signal(gives: [(when: { \"on\": true }, level: 15)])])",
    ),
];

const PRESS: BlockPos = BlockPos::new(8, 8, 8);
const SWITCH: BlockPos = BlockPos::new(7, 8, 8);

fn game() -> Game {
    let mut game = Game::of(&BLOCKS);
    game.load(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    assert!(game.trace.watch(Watcher::Host, PRESS, game.now));
    game
}

/// An app that holds what `game` came to.
pub(super) fn app(game: Game) -> App {
    let mut app = App::new();
    app.insert_main(RealmBlocks(game.world))
        .insert_resource(Blocks(game.registry))
        .insert_main(game.updates)
        .insert_main(game.fluids)
        .insert_main(game.areas)
        .insert_main(game.trace)
        .insert_resource(WorldClock::at(game.clock))
        .insert_resource(Tick(game.now));
    app
}

pub(super) fn lines(app: &mut App, pos: BlockPos) -> Vec<String> {
    let said = app.world_mut().run_system_once(
        move |explains: Explains<'_, '_>, trace: Main<'_, '_, MechanismTrace>| {
            let explains = explains.of(RealmId::MAIN).expect("the main realm is open");
            explains.lines(&trace, Watcher::Host, pos)
        },
    );
    said.unwrap()
}

/// A press that a signal turns on and that something stops: the level, who gives it, which block
/// does not move, and the switch it all follows from.
#[test]
fn a_press_that_does_not_move_says_what_it_hears_and_what_stops_it() {
    let mut game = game();
    game.set(PRESS, "press[facing=east]");
    game.set(at(9, 8, 8), "anchor");
    game.tick(&[(SWITCH, "switch[on=true]")]);
    game.settle();
    let mut app = app(game);
    let said = lines(&mut app, PRESS);
    assert_eq!(said[0], "signal 15 given at 7 8 8, 1 asked");
    let newest = said.iter().find(|line| line.contains(" ago, "));
    let newest = newest.expect("a decision");
    assert!(
        newest.ends_with("it pushes or pulls: stopped: the block at 9 8 8 does not move"),
        "{said:?}"
    );
    let source = said.iter().find(|line| line.starts_with("  after 7 8 8: "));
    assert!(source.is_some(), "{said:?}");
}

/// Rules are counted from 1, as in their file.
#[test]
fn a_rule_is_counted_from_one() {
    let mut game = game();
    game.set(PRESS, "eye");
    game.tick(&[(SWITCH, "anchor")]);
    game.settle();
    let said = lines(&mut app(game), PRESS).join("\n");
    assert!(
        said.contains("what is west of it changed: the test of rule 1 is not met"),
        "{said}"
    );
}

#[test]
fn a_block_that_did_nothing_or_is_not_loaded_says_so() {
    let mut app = app(game());
    let watched = "nothing happened here since it is watched";
    assert_eq!(lines(&mut app, PRESS), [watched]);
    let far = at(8, 999, 8);
    assert_eq!(lines(&mut app, far), ["not loaded now", watched]);
}

/// The host gets a report while it names a block, five a second at most, and its watch ends with it.
#[test]
fn reports_go_to_the_host_while_it_asks() {
    let wanted = Arc::new(Mutex::new(Some(PRESS)));
    let got = Arc::new(Mutex::new(Vec::new()));
    let mut game = game();
    game.trace.leave(Watcher::Host);
    let mut app = app(game);
    app.add_plugins(plugin)
        .init_resource::<Bodies>()
        .init_main::<crate::world::ServerSky>();
    let (asks, gives) = (Arc::clone(&wanted), Arc::clone(&got));
    publish_block_reports(
        &mut app,
        move || *asks.lock().unwrap(),
        move |report: BlockReport| {
            // Nothing is there: one would stand in the cell itself, at noon without a day.
            assert_eq!(report.light, Some((PRESS, 15)));
            gives.lock().unwrap().push(report.pos);
        },
    );
    let watches = |app: &mut App| {
        // As a fifth would be told: one place is taken or not.
        let world = app.world_mut();
        let mut trace = world.main_state_mut::<MechanismTrace>().unwrap();
        let others = (1..=4).filter(|&id| {
            let who = Watcher::Player(game_protocol::PlayerId::new(id).unwrap());
            trace.watch(who, PRESS, 0)
        });
        let left = others.count();
        for id in 1..=4 {
            trace.leave(Watcher::Player(game_protocol::PlayerId::new(id).unwrap()));
        }
        left == 3
    };
    for _ in 0..REPORT_TICKS * 2 {
        app.update();
        app.world_mut().resource_mut::<Tick>().0 += 1;
    }
    assert_eq!(*got.lock().unwrap(), [PRESS; 2]);
    assert!(watches(&mut app));
    *wanted.lock().unwrap() = None;
    app.update();
    assert_eq!(got.lock().unwrap().len(), 2);
    assert!(!watches(&mut app));
}

#[test]
fn times_are_said_in_seconds() {
    let ticks = u64::from(TICK_HZ);
    assert_eq!(seconds(0), "0.0 s");
    assert_eq!(seconds(ticks / 2), "0.5 s");
    assert_eq!(seconds(ticks * 90), "90.0 s");
    assert!(!seconds(u64::MAX).is_empty());
}
