//! A script that fails: what is lost is the event it failed on, not the script, unless it goes on failing.

use game_content::script_api::API;

use super::*;
use crate::faults::decides;

/// Asks more of the world than one event may.
const TOO_MANY_READS: &str = "for _ = 1, 1000 do blocks.get({ x = 0, y = 0, z = 0 }) end";
/// Ends the instance of the script that asks it.
const TOO_LONG: &str = "while true do end";

fn joined(player: u32) -> Event {
    Event::PlayersJoined(PlayersJoinedEvent { player })
}

/// The scripts run `ticks` later: what came of it.
fn after(host: &mut ScriptHost<Flat>, ticks: u64) -> Tick {
    NOW.set(NOW.get() + ticks);
    run(host)
}

/// Loads again the scripts that wait for it, as the server does between two ticks: those it stopped.
fn load_again(host: &mut ScriptHost<Flat>) -> Vec<Failure> {
    let mut stopped = Vec::new();
    while let Some(script) = host.to_load_again() {
        if let Back::Stopped(failure) = host.loaded_again(script.run()) {
            stopped.push(failure);
        }
    }
    stopped
}

/// Lets a second of the world pass, in which the scripts run once: the lines they wrote.
fn a_second(host: &mut ScriptHost<Flat>) -> Vec<String> {
    let tick = after(host, 30);
    assert_eq!(load_again(host), []);
    tick.lines.into_iter().map(|(_, line)| line).collect()
}

/// Runs the scripts for a few seconds: what they wrote meanwhile.
fn some_seconds(host: &mut ScriptHost<Flat>) -> Vec<String> {
    (0..5).flat_map(|_| a_second(host)).collect()
}

fn stopped(host: &mut ScriptHost<Flat>) -> Option<String> {
    host.take_stats(None).remove(0).stopped
}

/// What fails is the event, whether the script made an error, asked too much of the world or ran too long.
#[test]
fn the_event_after_one_that_failed_is_heard() {
    for fault in ["error('boom')", TOO_MANY_READS, TOO_LONG] {
        let mut host = loaded(&format!(
            "players.on_joined(function(event)
                if event.player == 1 then {fault} end
                print(event.player)
            end)"
        ));
        host.push(joined(1));
        host.push(joined(2));
        assert_eq!(some_seconds(&mut host), ["2"], "after {fault}");
        assert_eq!(stopped(&mut host), None, "after {fault}");
    }
}

/// A script that fails at every event is given a few more, then none.
#[test]
fn a_script_that_goes_on_failing_is_stopped() {
    for fault in ["error('boom')", TOO_MANY_READS, TOO_LONG] {
        let mut host = loaded(&format!("players.on_joined(function() {fault} end)"));
        let failed = (1..=600).find(|&second| {
            host.push(joined(second));
            a_second(&mut host);
            stopped(&mut host).is_some()
        });
        let seconds = failed.unwrap_or_else(|| panic!("it runs on after {fault}"));
        assert!(seconds > 1, "stopped by its first failure, {fault}");
        assert!(!host.hears(Hook::PlayersJoined));
    }
}

/// A script asked about an action fails: that action is refused, and the next is asked about.
#[test]
fn a_script_that_fails_deciding_refuses_that_action_alone() {
    for fault in ["error('boom')", TOO_MANY_READS] {
        let mut host = loaded(&format!(
            "blocks.on_breaking(function(event)
                if event.player == 7 then {fault} end
                if event.player == 8 then blocks.refuse('kept') end
            end)"
        ));
        let (world, refused) = host.decide(Flat, &breaking(7));
        assert!(world.is_some());
        assert_eq!(refused.expect("the action it failed on").why, "", "{fault}");
        some_seconds(&mut host);
        let (_, refused) = host.decide(Flat, &breaking(8));
        assert_eq!(refused.expect("refused").why, "kept", "after {fault}");
        let (_, refused) = host.decide(Flat, &breaking(9));
        assert_eq!(refused, None, "after {fault}");
    }
}

/// A player who does again and again what a script is wrong about closes nothing else, however long it lasts. The
/// script's failures on what it hears afterwards count as ever, and those were not among them.
#[test]
fn errors_in_decisions_never_stop_the_script() {
    for fault in ["error('boom')", TOO_MANY_READS] {
        let mut host = loaded(&format!(
            "blocks.on_breaking(function(event) if event.player == 7 then {fault} end end)
            players.on_joined(function() error('boom') end)"
        ));
        for second in 0..60 {
            let (_, refused) = host.decide(Flat, &breaking(7));
            assert!(refused.is_some(), "{fault}, second {second}");
            let (_, refused) = host.decide(Flat, &breaking(9));
            assert_eq!(refused, None, "{fault}, second {second}");
            let tick = after(&mut host, 30);
            assert_eq!(tick.failures.len(), 1, "{fault}, second {second}");
            assert!(!tick.failures[0].stopped, "{fault}, second {second}");
        }
        host.push(joined(1));
        a_second(&mut host);
        assert_eq!(stopped(&mut host), None, "after {fault}");
        for player in 2..=10 {
            host.push(joined(player));
            a_second(&mut host);
        }
        assert!(stopped(&mut host).is_some(), "after {fault}");
        let (_, refused) = host.decide(Flat, &breaking(9));
        assert!(refused.is_some(), "stopped, it opens nothing, {fault}");
    }
}

/// Where one second of failures stops a script, however the settings say it, an error in a decision does as well.
#[test]
fn an_error_in_a_decision_stops_a_script_that_its_first_failure_stops() {
    for (failures, failure_seconds) in [(1, 60), (10, 1)] {
        let mut host = host(Limits {
            failures,
            failure_seconds,
            ..Limits::default()
        });
        host.load("ns:test", "blocks.on_breaking(function() error('no') end)")
            .expect("loads");
        host.decide(Flat, &breaking(7));
        assert!(
            run(&mut host).failures[0].stopped,
            "{failures} of {failure_seconds}"
        );
    }
}

/// The questions too many are an error a script may catch: it goes on with all it holds, and is still told no.
#[test]
fn a_question_too_many_is_an_error_of_the_script() {
    let mut host = loaded(
        "local events = 0
        blocks.on_broken(function(event)
            events += 1
            local asked = 0
            for _ = 1, 300 do
                if pcall(blocks.get, event.at) then asked += 1 end
            end
            print(events, asked, pcall(storage.get, 'a'))
        end)",
    );
    for events in 1..=2 {
        host.push(broken(7));
        let tick = run(&mut host);
        assert_eq!(tick.failures, []);
        let [line] = &printed(&tick)[..] else {
            panic!("{:?}", tick.lines);
        };
        assert!(line.starts_with(&format!("{events}\t256\tfalse")), "{line}");
        assert!(line.contains("questions"), "{line}");
    }
}

/// The guest counts what costs several questions as the host does: one too many never ends the instance.
#[test]
fn a_structure_too_many_is_an_error_of_the_script() {
    let mut host = loaded(
        "local events = 0
        blocks.on_broken(function(event)
            events += 1
            local asked = 0
            for _ = 1, 40 do
                if pcall(blocks.structure, event.at) then asked += 1 end
            end
            print(events, asked)
        end)",
    );
    for expected in ["1\t32", "2\t32"] {
        host.push(broken(7));
        let tick = run(&mut host);
        assert_eq!(tick.failures, []);
        assert_eq!(printed(&tick), [expected]);
    }
}

/// A script whose instance is lost hears what waited meanwhile, with what its pack keeps and its timers, and none of
/// its local variables.
#[test]
fn a_script_loaded_again_has_all_but_its_local_variables() {
    let mut host = loaded(&format!(
        "local events = 0
        players.on_joined(function(event)
            events += 1
            if event.player == 1 then storage.set('kept', 1) timers.start('later', 60) end
            if event.player == 2 then storage.set('kept', 2) timers.stop('later') {TOO_LONG} end
            print(event.player, events, storage.get('kept'), timers.left('later') ~= nil)
        end)"
    ));
    for player in 1..=3 {
        host.push(joined(player));
    }
    let tick = run(&mut host);
    assert_eq!(printed(&tick), ["1\t1\t1\ttrue"]);
    let [failure] = &tick.failures[..] else {
        panic!("{:?}", tick.failures);
    };
    assert_eq!(failure.why, "it ran too long");
    assert!(!failure.stopped);
    assert_eq!(tick.waiting, 1);

    // Not before a second has passed, and what comes meanwhile waits.
    assert!(host.to_load_again().is_none());
    host.push(joined(4));
    assert!(printed(&after(&mut host, 29)).is_empty());
    assert!(host.to_load_again().is_none());
    after(&mut host, 1);
    assert_eq!(load_again(&mut host), []);
    let tick = run(&mut host);
    assert_eq!(printed(&tick), ["3\t1\t1\ttrue", "4\t2\t1\ttrue"]);
}

/// What waits for a script being loaded again is bounded as ever.
#[test]
fn the_queue_of_a_script_that_is_not_there_yet_is_bounded() {
    let mut host = host(Limits {
        waiting: 3,
        ..Limits::default()
    });
    let source = format!("players.on_joined(function(e) if e.player == 1 then {TOO_LONG} end end)");
    host.load("ns:test", &source).expect("loads");
    host.push(joined(1));
    run(&mut host);
    for player in 2..=9 {
        host.push(joined(player));
    }
    let stats = host.take_stats(None).remove(0);
    assert_eq!((stats.waiting, stats.dropped, stats.failed), (3, 5, 1));
}

/// One that decides would forget what it protects: it stays closed until a reload, for all it is asked about.
#[test]
fn a_script_that_decides_and_loses_its_instance_stays_closed() {
    let placing = Event::BlocksPlacing(BlocksPlacingEvent {
        player: 7,
        at: Pos {
            x: 4,
            y: 0,
            z: -4,
            realm: None,
        },
        block: "ns:block".to_owned(),
    });
    let mut host = loaded(&format!(
        "blocks.on_placing(function() end)
        blocks.on_broken(function() {TOO_LONG} end)"
    ));
    assert_eq!(host.decide(Flat, &placing).1, None);
    host.push(broken(7));
    let tick = run(&mut host);
    assert!(tick.failures[0].stopped, "{:?}", tick.failures);
    for _ in 0..3 {
        after(&mut host, 30);
        assert!(host.to_load_again().is_none());
        assert!(host.decide(Flat, &placing).1.is_some());
    }
    // Lost within the decision itself: the same.
    let mut host = loaded(&format!("blocks.on_placing(function() {TOO_LONG} end)"));
    assert!(host.decide(Flat, &placing).1.is_some());
    assert!(run(&mut host).failures[0].stopped);
    assert!(host.to_load_again().is_none());
}

/// Every event that is asked before something is done is known as such: a script that hears one is never loaded again
/// on its own. Those are the events of a module with a `refuse`, named by what is being done.
#[test]
fn every_event_asked_before_is_known_to_decide() {
    let mut found = 0;
    for module in API {
        let refuses = (module.commands.iter()).any(|command| command.name == "refuse");
        for event in module.events {
            let first = event.name.split('_').next().unwrap_or_default();
            let asked = refuses && first.ends_with("ing");
            let host = loaded(&format!(
                "{}.on_{}(function() end)",
                module.name, event.name
            ));
            let hears = host.scripts_hear();
            assert_eq!(hears.len(), 1, "{}.{}", module.name, event.name);
            assert_eq!(decides(hears[0]), asked, "{}.{}", module.name, event.name);
            found += usize::from(asked);
        }
    }
    assert_eq!(found, 15);
}

/// Several are loaded one after the other, and what was begun for scripts that a reload replaced is left.
#[test]
fn scripts_are_loaded_again_one_at_a_time_and_a_reload_comes_first() {
    let two_that_fail = || {
        let mut host = host(Limits::default());
        for name in ["ns:a", "ns:b"] {
            let source = format!("players.on_joined(function() {TOO_LONG} end)");
            host.load(name, &source).expect("loads");
        }
        host
    };
    let mut old = two_that_fail();
    old.push(joined(1));
    run(&mut old);
    after(&mut old, 30);
    let first = old.to_load_again().expect("the first");
    assert!(old.to_load_again().is_none(), "one at a time");

    let mut new = two_that_fail();
    assert_eq!(new.take_over(&mut old), []);
    new.push(joined(1));
    run(&mut new);
    after(&mut new, 30);
    let own = new.to_load_again().expect("its own");
    assert_eq!(new.loaded_again(first.run()), Back::Left);
    assert!(new.to_load_again().is_none(), "its own is still awaited");
    assert_eq!(new.loaded_again(own.run()), Back::Loaded);
    assert!(new.to_load_again().is_some(), "then the other one");
}

/// One that is not what it was, or that does not load, is stopped: the server counts on what it said it hears.
#[test]
fn a_script_loaded_again_otherwise_is_stopped() {
    for (source, why) in [
        ("players.on_left(function() end)", "does not hear"),
        ("error('not now')", "not now"),
    ] {
        let mut host = loaded(&format!("players.on_joined(function() {TOO_LONG} end)"));
        host.push(joined(1));
        run(&mut host);
        after(&mut host, 30);
        let mut script = host.to_load_again().expect("lost");
        script.source = source.into();
        let Back::Stopped(failure) = host.loaded_again(script.run()) else {
            panic!("it is taken back");
        };
        assert!(failure.stopped && failure.why.contains(why), "{failure:?}");
        assert!(stopped(&mut host).is_some());
        assert!(!host.hears(Hook::PlayersJoined));
    }
}

/// A timer whose handler fails is not lost, and not heard again at once either: one passing fault would stop its
/// script in a few ticks.
#[test]
fn a_timer_whose_handler_failed_is_heard_a_second_later() {
    let mut host = loaded(
        "local heard = 0
        players.on_joined(function() timers.start('t', 1) end)
        timers.on_fired(function()
            heard += 1
            if heard == 1 then error('once') end
            print('heard', heard)
        end)",
    );
    host.push(joined(1));
    run(&mut host);
    let failed = after(&mut host, 30);
    assert_eq!(failed.failures.len(), 1);
    assert_eq!(failed.changes, [], "it is still saved as it was");
    assert!(!host.has_due(NOW.get()));
    assert!(printed(&after(&mut host, 29)).is_empty());
    assert_eq!(printed(&after(&mut host, 1)), ["heard\t2"]);
    assert!(!host.has_due(u64::MAX));
}

/// The failures of one second count once, and those long past not at all.
#[test]
fn failures_far_apart_never_stop_a_script() {
    let mut host = loaded("players.on_joined(function() error('boom') end)");
    for _ in 0..50 {
        for player in 1..=20 {
            host.push(joined(player));
        }
        let tick = after(&mut host, 7 * 30);
        assert_eq!(tick.failures.len(), 20);
    }
    let stats = host.take_stats(None).remove(0);
    assert_eq!((stats.failed, stats.stopped), (1000, None));
}

/// Whatever a script calls without what it takes, the mistake is an error it hears of: never the end of its instance,
/// which would keep closed all that a script decides.
#[test]
fn a_call_without_its_arguments_never_ends_the_instance() {
    let names: Vec<String> = (API.iter())
        .flat_map(|module| {
            let reads = module.reads.iter().map(|read| read.name);
            let commands = module.commands.iter().map(|command| command.name);
            reads
                .chain(commands)
                .map(|name| format!("{}.{name}", module.name))
        })
        .collect();
    let mut host = loaded(&format!(
        "local calls = {{ {} }}
        players.on_joined(function(event)
            pcall(calls[event.player])
            print(event.player)
        end)",
        names.join(", ")
    ));
    for (number, name) in (1..).zip(&names) {
        host.push(joined(number));
        let tick = run(&mut host);
        assert_eq!(tick.failures, [], "{name}");
        assert_eq!(printed(&tick), [number.to_string()], "{name}");
    }
}

/// A timer whose value its script cannot digest is heard less and less often: it neither stops the script, nor again
/// after each reload.
#[test]
fn a_timer_that_always_fails_never_stops_its_script() {
    let mut host = loaded(
        "players.on_joined(function() timers.start('bad', 1) end)
        timers.on_fired(function() error('every time') end)
        players.on_left(function() print('here') end)",
    );
    host.push(joined(1));
    run(&mut host);
    let mut failed = Vec::new();
    for second in 1..=600_u32 {
        let tick = after(&mut host, 30);
        failed.extend(tick.failures.iter().map(|failure| {
            assert!(!failure.stopped, "after {second} seconds");
            second
        }));
    }
    // One second later, then two, four...
    assert_eq!(failed[..7], [1, 2, 4, 8, 16, 32, 64]);
    assert!(
        failed.windows(2).all(|two| two[1] - two[0] <= 64),
        "{failed:?}"
    );
    host.push(Event::PlayersLeft(PlayersLeftEvent { player: 1 }));
    assert_eq!(printed(&run(&mut host)), ["here"]);
}

/// With the limits of a server: a script that fails at every event takes nothing from its neighbour, stopped or not.
#[test]
fn a_script_that_goes_on_failing_leaves_the_others_running() {
    let mut host = loaded("players.on_joined(function() error('boom') end)");
    let other = "players.on_joined(function(event) print(event.player) end)";
    host.load("other:mod", other).expect("loads");
    for second in 1..=20 {
        host.push(joined(second));
        assert_eq!(a_second(&mut host), [second.to_string()]);
    }
    assert!(stopped(&mut host).is_some());
}
