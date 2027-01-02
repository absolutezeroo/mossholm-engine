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
        key: Some("first".to_owned()),
        why: "slow".to_owned(),
    })
}

#[test]
fn a_pack_hears_of_other_realms_when_it_says_it_knows_of_them() {
    let source = "blocks.on_broken(function(event) print('broken', event.at.realm) end)
        players.on_realm_changed(function(event) print('changed', event.player, event.from, event.to) end)
        players.on_realm_refused(function(event) print('refused', event.player, event.to, event.key, event.why) end)";
    for (knows, heard) in [
        (
            true,
            &[
                "broken\t3",
                "broken\tnil",
                "changed\t7\tnil\t3",
                "refused\t7\tns:depths\tfirst\tslow",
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

/// What becomes of a realm that is made on demand, in the order it does.
fn lives_of(key: Option<&str>) -> [Event; 4] {
    let (realm, key) = ("ns:depths".to_owned(), key.map(str::to_owned));
    [
        Event::RealmsRefused(RealmsRefusedEvent {
            realm: realm.clone(),
            key: key.clone(),
            why: "too many".to_owned(),
        }),
        Event::RealmsOpened(RealmsOpenedEvent {
            realm: realm.clone(),
            key: key.clone(),
            number: DEPTHS,
            made: true,
        }),
        Event::RealmsEmptied(RealmsEmptiedEvent {
            realm: realm.clone(),
            key: key.clone(),
            number: DEPTHS,
        }),
        Event::RealmsEnded(RealmsEndedEvent {
            realm,
            key,
            number: DEPTHS,
        }),
    ]
}

#[test]
fn what_becomes_of_a_realm_is_told_to_the_packs_that_know_of_them() {
    let source = "realms.on_refused(function(e) print('refused', e.realm, e.key, e.why) end)
        realms.on_opened(function(e) print('opened', e.realm, e.key, e.number, e.made) end)
        realms.on_emptied(function(e) print('emptied', e.realm, e.key, e.number) end)
        realms.on_ended(function(e) print('ended', e.realm, e.key, e.number) end)";
    let mut host = host_of(true, source);
    lives_of(Some("first"))
        .into_iter()
        .for_each(|event| host.push(event));
    assert_eq!(
        lines(&mut host),
        [
            "refused\tns:depths\tfirst\ttoo many",
            "opened\tns:depths\tfirst\t3\ttrue",
            "emptied\tns:depths\tfirst\t3",
            "ended\tns:depths\tfirst\t3",
        ]
    );
    // One there is one of has no key to tell.
    host.push(lives_of(None)[1].clone());
    assert_eq!(lines(&mut host), ["opened\tns:depths\tnil\t3\ttrue"]);
    let mut host = host_of(false, source);
    lives_of(Some("first"))
        .into_iter()
        .for_each(|event| host.push(event));
    assert_eq!(host.waiting(), 0);
}

#[test]
fn a_realm_is_found_by_its_key_and_told_by_it() {
    let source = "blocks.on_broken(function()
            print(realms.key(3), realms.key(8), realms.key())
            print(realms.find('ns:depths', 'first'), realms.find('ns:depths', 'other'), realms.find('ns:depths'))
        end)";
    for (knows, heard) in [
        (true, ["first\tnil\tnil", "3\tnil\tnil"]),
        (false, ["nil\tnil\tnil", "nil\tnil\tnil"]),
    ] {
        let mut host = host_of(knows, source);
        host.push(broken_in(None));
        assert_eq!(lines(&mut host), heard, "{knows}");
    }
}

/// Who may come in is a list of players that is not empty, and no longer than a realm takes: whatever else is an error of the script, and
/// nothing it asked is made.
#[test]
fn realms_are_asked_for_by_their_keys() {
    let source = "blocks.on_broken(function()
            realms.open('ns:depths')
            realms.open('ns:depths', 'first')
            realms.open('ns:depths', 'first', { 7, 9 })
            realms.close('ns:depths', 'first')
            players.send(7, 'ns:depths', 'first')
        end)";
    let mut host = host_of(true, source);
    host.push(broken_in(None));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let asked: Vec<_> = tick.commands.iter().map(|asked| &asked.command).collect();
    let [
        Command::RealmsOpen(kept),
        Command::RealmsOpen(anyone),
        Command::RealmsOpen(listed),
        Command::RealmsClose(close),
        Command::PlayersSend(send),
    ] = asked.as_slice()
    else {
        panic!("{asked:?}");
    };
    assert_eq!((kept.key.as_deref(), &kept.players), (None, &None));
    assert_eq!(
        (anyone.key.as_deref(), &anyone.players),
        (Some("first"), &None)
    );
    assert_eq!(listed.players.as_deref(), Some(&[7, 9][..]));
    assert_eq!(
        (
            close.realm.as_str(),
            close.key.as_deref(),
            send.key.as_deref()
        ),
        ("ns:depths", Some("first"), Some("first"))
    );

    for wrong in [
        "{}",
        "'all'",
        "{ 'one' }",
        "{ 0 }",
        "{ -1 }",
        "table.create(65, 7)",
        "table.create(1000000, 7)",
        "setmetatable({}, { __len = function() return 3 end })",
    ] {
        let source = format!(
            "blocks.on_broken(function()
                realms.close('ns:depths', 'first')
                realms.open('ns:depths', 'first', {wrong})
            end)"
        );
        let mut host = host_of(true, &source);
        host.push(broken_in(None));
        let tick = run(&mut host);
        assert_eq!(tick.failures.len(), 1, "{wrong}");
        assert!(tick.commands.is_empty(), "{wrong}");
    }
}

/// A player is kept where it is by who knows of realms alone, and by one that cannot answer.
#[test]
fn a_script_keeps_a_player_from_going() {
    let going = |key: Option<&str>| {
        Event::PlayersGoing(PlayersGoingEvent {
            player: 7,
            to: "ns:depths".to_owned(),
            key: key.map(str::to_owned),
        })
    };
    let source = "players.on_going(function(e)
            assert(e.player == 7 and e.to == 'ns:depths')
            if e.key == 'first' then players.refuse('not yours') end
            if e.key == nil then players.refuse() end
            if e.key == 'wrong' then error('boom') end
        end)";
    for (knows, answers) in [
        (true, [Some("not yours"), Some(""), Some(""), None]),
        (false, [None; 4]),
    ] {
        let mut host = host_of(knows, source);
        assert!(host.decides(Hook::PlayersGoing));
        for (key, wanted) in [Some("first"), None, Some("wrong"), Some("other")]
            .into_iter()
            .zip(answers)
        {
            let (_, refused) = host.decide(Flat, &going(key));
            let why = refused.map(|refused| refused.why);
            assert_eq!(why.as_deref(), wanted, "{knows} {key:?}");
        }
    }
    // Anywhere else it refuses nothing: the server says so to who asks it.
    let mut host = host_of(
        true,
        "blocks.on_broken(function() players.refuse('no') end)",
    );
    host.push(broken_in(None));
    let tick = run(&mut host);
    assert!(matches!(
        tick.commands.as_slice(),
        [asked] if matches!(asked.command, Command::PlayersRefuse(_))
    ));
}

/// What waits for a player is no matter of realms: every pack may show it.
#[test]
fn what_waits_for_players_is_read_and_asked_for() {
    let source = "held.on_added(function(e)
            for _, left in held.list(e.player) do
                print(left.slot, left.item, left.count, left.wear, left.realm, left.left, left.returns)
                held.give(e.player, left.slot)
            end
            print(#held.list(8), pcall(function() held.list(7)[1].count = 64 end))
        end)
        held.on_taken(function(e) print('taken', e.player, e.realm, e.item, e.count) end)
        held.on_expired(function(e) print(e.player, e.realm, e.item, e.count) end)";
    let mut host = host_of(false, source);
    host.push(Event::HeldAdded(HeldAddedEvent {
        player: 7,
        realm: "ns:depths".to_owned(),
    }));
    host.push(Event::HeldTaken(HeldTakenEvent {
        player: 7,
        realm: "ns:depths".to_owned(),
        item: "ns:item".to_owned(),
        count: 12,
    }));
    host.push(Event::HeldExpired(HeldExpiredEvent {
        player: 7,
        realm: "ns:depths".to_owned(),
        item: "ns:item".to_owned(),
        count: 3,
    }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let said: Vec<_> = (tick.lines.iter()).map(|(_, line)| line.as_str()).collect();
    assert_eq!(said.len(), 4);
    assert_eq!(said[0], "2\tns:item\t12\t1\tns:depths\t90.5\ttrue");
    assert!(said[1].starts_with("0\tfalse\t"), "{}", said[1]);
    assert_eq!(said[2], "taken\t7\tns:depths\tns:item\t12");
    assert_eq!(said[3], "7\tns:depths\tns:item\t3");
    let [asked] = tick.commands.as_slice() else {
        panic!("{:?}", tick.commands);
    };
    let Command::HeldGive(give) = &asked.command else {
        panic!("{asked:?}");
    };
    assert_eq!((give.player, give.slot), (7, 2));
}
