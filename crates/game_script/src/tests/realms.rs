//! What scripts hear, read and ask of other realms than the main one, and what those of a pack that does not say
//! `realms: true` are kept from.

use super::*;

/// The realm [`Flat`] has beside the main one in these tests.
const DEPTHS: u32 = 3;

/// A host where `ns:test`, of a pack that knows of realms or not, runs `source`, a realm being open beside the main one.
fn host_of(knows: bool, source: &str) -> ScriptHost<Flat> {
    BESIDE.set(Some(DEPTHS));
    let mut host = host(Limits::default());
    if knows {
        host.expect_realms("ns:test");
    }
    host.load("ns:test", source).expect("the script loads");
    host
}

fn lines(host: &mut ScriptHost<Flat>) -> Vec<String> {
    let tick = run(host);
    assert_eq!(tick.failures, []);
    tick.lines.into_iter().map(|(_, line)| line).collect()
}

fn at(realm: Option<u32>) -> Pos {
    Pos {
        x: 4,
        y: 0,
        z: -4,
        realm,
    }
}

fn broken_in(realm: Option<u32>) -> Event {
    Event::BlocksBroken(BlocksBrokenEvent {
        player: 7,
        at: at(realm),
        origin: at(realm),
        part: 0,
        block: "ns:block".to_owned(),
        was: "ns:block".to_owned(),
        revision: 1,
    })
}

fn breaking_in(realm: Option<u32>) -> Event {
    Event::BlocksBreaking(BlocksBreakingEvent {
        player: 7,
        at: at(realm),
        block: "ns:block".to_owned(),
    })
}

fn changed() -> Event {
    Event::PlayersRealmChanged(PlayersRealmChangedEvent {
        player: 7,
        from: None,
        to: Some(DEPTHS),
    })
}

fn refused() -> Event {
    Event::PlayersRealmRefused(PlayersRealmRefusedEvent {
        player: 7,
        to: "ns:depths".to_owned(),
        why: "slow".to_owned(),
    })
}

#[test]
fn a_pack_hears_of_other_realms_when_it_says_it_knows_of_them() {
    let source = "blocks.on_broken(function(event) print('broken', event.at.realm) end)
        players.on_realm_changed(function(event) print('changed', event.player, event.from, event.to) end)
        players.on_realm_refused(function(event) print('refused', event.player, event.to, event.why) end)";
    for (knows, heard) in [
        (
            true,
            &[
                "broken\t3",
                "broken\tnil",
                "changed\t7\tnil\t3",
                "refused\t7\tns:depths\tslow",
            ][..],
        ),
        (false, &["broken\tnil"][..]),
    ] {
        let mut host = host_of(knows, source);
        for event in [
            broken_in(Some(DEPTHS)),
            broken_in(None),
            changed(),
            refused(),
        ] {
            // Told to it by name or to all.
            host.push(event);
        }
        assert_eq!(lines(&mut host), heard, "{knows}");
        host.tell("ns:test", broken_in(Some(DEPTHS)));
        assert_eq!(lines(&mut host).len(), usize::from(knows), "{knows}");
    }
}

/// It would decide with what it reads of the main realm.
#[test]
fn a_pack_decides_nothing_where_it_hears_nothing() {
    let source = "blocks.on_breaking(function(event) blocks.refuse('kept') end)";
    for knows in [true, false] {
        let mut host = host_of(knows, source);
        let (_, refused) = host.decide(Flat, &breaking_in(Some(DEPTHS)));
        assert_eq!(refused.is_some(), knows);
        let (_, refused) = host.decide(Flat, &breaking_in(None));
        assert!(refused.is_some(), "as ever in the main one");
    }
}

/// Each question is answered of the realm its place names, one after the other, and nothing of one that is not open.
#[test]
fn what_is_read_is_of_the_realm_that_is_named() {
    let source = "blocks.on_broken(function(event)
            local there = { x = 4, y = 0, z = -4, realm = 3 }
            local gone = { x = 4, y = 0, z = -4, realm = 8 }
            print(blocks.get(event.at), blocks.get(there), blocks.get(gone), blocks.get(event.at))
            print(time.hour(), time.hour(3), time.hour(8))
            print(players.position(9) and players.position(9).realm, creatures.gauge(6, 'ns:life'), creatures.get(6) ~= nil)
            print(realms.name(), realms.name(3), realms.name(8))
            print(realms.is_open(), realms.is_open(3), realms.is_open(8))
            print(#realms.all(), #realms.numbers(), #realms.players(), #realms.players(3), #realms.players(8))
        end)";
    let mut host = host_of(true, source);
    host.push(broken_in(None));
    assert_eq!(
        lines(&mut host),
        [
            "ns:block\tns:other\tnil\tns:block",
            "18.5\t6\t12",
            "3\t4\ttrue",
            "main\tns:depths\tnil",
            "true\ttrue\tfalse",
            "2\t1\t1\t1\t0",
        ]
    );
    // To a pack that does not know of them, none is open and nobody is there.
    let mut host = host_of(false, source);
    host.push(broken_in(None));
    assert_eq!(
        lines(&mut host),
        [
            "ns:block\tnil\tnil\tns:block",
            "18.5\t12\t12",
            "nil\tnil\tfalse",
            "main\tnil\tnil",
            "true\tfalse\tfalse",
            "2\t0\t1\t0\t0",
        ]
    );
}

#[test]
fn a_realm_is_named_in_what_is_asked() {
    let source = "blocks.on_broken(function(event)
            blocks.set(event.at, 'ns:block')
            time.set(6, 3)
            weather.free()
            weather.free(3)
            players.send(7, 'ns:depths')
        end)";
    let mut host = host_of(true, source);
    host.push(broken_in(Some(DEPTHS)));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let asked: Vec<_> = tick.commands.iter().map(|asked| &asked.command).collect();
    let [
        Command::BlocksSet(set),
        Command::TimeSet(time),
        Command::WeatherFree(here),
        Command::WeatherFree(there),
        Command::PlayersSend(send),
    ] = asked.as_slice()
    else {
        panic!("{asked:?}");
    };
    assert_eq!((set.at.realm, time.realm), (Some(DEPTHS), Some(DEPTHS)));
    assert_eq!((here.realm, there.realm), (None, Some(DEPTHS)));
    assert_eq!((send.player, send.realm.as_str()), (7, "ns:depths"));
}

/// A pack that guards is one that knows of realms, all of whose scripts are there and run.
#[test]
fn a_pack_guards_while_all_its_scripts_run() {
    let source =
        "blocks.on_broken(function(event) if event.player == 7 then error('boom') end end)";
    let mut host = host(strict());
    for (name, knows) in [
        ("a:one", true),
        ("a:two", true),
        ("b:one", false),
        ("c:one", true),
    ] {
        if knows {
            host.expect_realms(name);
        }
        let source = if name == "a:two" { source } else { "" };
        host.load(name, source).expect("loads");
    }
    let guards = |host: &ScriptHost<Flat>| host.guards().into_iter().collect::<Vec<_>>();
    assert_eq!(guards(&host), ["a", "c"]);
    host.load("c:two", "not a script")
        .expect_err("it does not load");
    assert_eq!(guards(&host), ["a"]);
    host.push(broken(7));
    assert!(run(&mut host).failures[0].stopped);
    assert_eq!(guards(&host), [] as [&str; 0]);
}

/// What waited for the scripts of a pack that knew of realms is not for those loaded again that do not.
#[test]
fn what_waits_is_dropped_when_the_pack_knows_of_realms_no_more() {
    let source = "blocks.on_broken(function(event) print(event.at.realm) end)";
    let mut old = host_of(true, source);
    old.push(broken_in(Some(DEPTHS)));
    old.push(broken_in(None));
    let mut new = host_of(false, source);
    assert_eq!(new.take_over(&mut old), []);
    assert_eq!(new.waiting(), 1);
    assert_eq!(lines(&mut new), ["nil"]);
}
