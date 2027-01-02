//! The commands each pack may ask in a tick (ADR 0104): past them its next event waits, and the others go on.

use super::*;

/// Asks as many commands as the number of the player it hears of.
const ASKS_THAT_MANY: &str = "players.on_joined(function(event)
    for _ = 1, event.player do sounds.play('ns:sound', { x = 0, y = 0, z = 0 }) end
end)";

fn joined(player: u32) -> Event {
    Event::PlayersJoined(PlayersJoinedEvent { player })
}

/// A host whose packs ask `pack` commands a tick each, and `all` together, running `scripts`.
fn with_quotas(pack: usize, all: usize, scripts: &[(&str, &str)]) -> ScriptHost<Flat> {
    let mut host = host(Limits {
        pack_tick_commands: pack,
        tick_commands: all,
        ..Limits::default()
    });
    for (name, source) in scripts {
        host.load(name, source).expect("loads");
    }
    host
}

/// The items that a block whose pack says nothing gives, once the scripts were asked.
fn given(host: &mut ScriptHost<Flat>) -> Vec<String> {
    let giving = ItemsBlockGivesEvent {
        player: None,
        at: Pos {
            x: 4,
            y: 0,
            z: -4,
            realm: None,
        },
        block: "ns:block".to_owned(),
        way: "broken".to_owned(),
        tool: None,
        gives: Vec::new(),
    };
    let (_, gives) = host.give(Flat, giving, |_| Some(64));
    gives.into_iter().map(|given| given.item).collect()
}

/// How many commands the script `name` asks in the next tick.
fn asked_by(tick: &Tick, name: &str) -> usize {
    let asked = tick.commands.iter().filter(|asked| asked.script == name);
    asked.count()
}

/// The commands asked in each of the next `count` ticks.
fn ticks(host: &mut ScriptHost<Flat>, count: usize) -> Vec<usize> {
    (0..count).map(|_| run(host).commands.len()).collect()
}

/// An event is never cut in two: one past the quota is made whole, and its pack pays for it before its next.
#[test]
fn an_event_past_the_quota_is_whole_and_the_next_waits_until_it_is_paid() {
    let mut host = with_quotas(10, 1000, &[("ns:a", ASKS_THAT_MANY)]);
    host.push(joined(35));
    host.push(joined(1));
    // 35 leaves 25 to pay after the first tick, 15, then 5, which is within the quota.
    assert_eq!(ticks(&mut host, 5), [35, 0, 0, 1, 0]);
    assert_eq!(host.waiting(), 0);
    assert!(!host.owes());
}

/// What is owed goes on being paid though nothing happens: the server runs the scripts for it.
#[test]
fn what_is_owed_is_said_until_it_is_paid() {
    let mut host = with_quotas(10, 1000, &[("ns:a", ASKS_THAT_MANY)]);
    host.push(joined(25));
    let owes: [bool; 3] = std::array::from_fn(|_| {
        run(&mut host);
        host.owes()
    });
    assert_eq!(owes, [true, true, false]);
    // Within the quota, a tick pays all of it.
    host.push(joined(10));
    run(&mut host);
    assert!(!host.owes());
}

#[test]
fn the_scripts_of_a_pack_share_its_commands_and_another_pack_has_its_own() {
    let scripts = [
        ("ns:a", ASKS_THAT_MANY),
        ("ns:b", ASKS_THAT_MANY),
        ("other:a", ASKS_THAT_MANY),
    ];
    let mut host = with_quotas(10, 1000, &scripts);
    host.push(joined(10));
    let first = run(&mut host);
    let of = |tick: &Tick| ["ns:a", "ns:b", "other:a"].map(|name| asked_by(tick, name));
    assert_eq!(of(&first), [10, 0, 10]);
    assert_eq!(of(&run(&mut host)), [0, 10, 0]);
}

/// Two noisy packs, whose events are all older, leave a third its share of what all may ask together.
#[test]
fn a_quiet_pack_has_its_turn_beside_noisy_ones() {
    let quiet = "players.on_left(function()
        sounds.play('ns:sound', { x = 0, y = 0, z = 0 })
    end)";
    let scripts = [
        ("noisy:a", ASKS_THAT_MANY),
        ("loud:a", ASKS_THAT_MANY),
        ("quiet:a", quiet),
    ];
    let mut host = with_quotas(48, 48, &scripts);
    for _ in 0..100 {
        host.push(joined(4));
    }
    host.push(Event::PlayersLeft(PlayersLeftEvent { player: 7 }));
    let tick = run(&mut host);
    assert_eq!(asked_by(&tick, "quiet:a"), 1);
    // What it leaves is not lost.
    assert!(tick.commands.len() >= 48, "{}", tick.commands.len());
    assert!(asked_by(&tick, "noisy:a") >= 16 && asked_by(&tick, "loud:a") >= 16);
}

/// When all the commands of a tick are spent by one event, nobody waits for ever: the oldest goes first.
#[test]
fn the_oldest_event_goes_first_when_all_commands_are_spent() {
    let scripts = [("noisy:a", ASKS_THAT_MANY), ("quiet:a", ASKS_THAT_MANY)];
    let mut host = with_quotas(10, 10, &scripts);
    for _ in 0..3 {
        host.push(joined(10));
    }
    let asked: [[usize; 2]; 6] = std::array::from_fn(|_| {
        let tick = run(&mut host);
        [asked_by(&tick, "noisy:a"), asked_by(&tick, "quiet:a")]
    });
    assert_eq!(
        asked,
        [[10, 0], [0, 10], [10, 0], [0, 10], [10, 0], [0, 10]]
    );
}

/// A command counts for what the server says it costs, and a message to another mod for one.
#[test]
fn a_costly_command_and_a_message_count() {
    let source = "players.on_joined(function(event)
        if event.player == 1 then items.craft(7, 'ns:made', 1) end
        if event.player == 2 then mods.send('ns:b', 'a') mods.send('ns:b', 'b') end
        print(event.player)
    end)";
    for (first, quota) in [(1, 16), (2, 2)] {
        let listens = "mods.on_message(function() end)";
        let scripts = [("ns:a", source), ("ns:b", listens)];
        let mut host = with_quotas(quota, 1000, &scripts);
        host.push(joined(first));
        host.push(joined(3));
        assert_eq!(printed(&run(&mut host)), [first.to_string()]);
        assert_eq!(printed(&run(&mut host)), ["3"]);
    }
}

/// An event that failed asked for nothing.
#[test]
fn a_failed_event_counts_for_nothing() {
    let source = "players.on_joined(function(event)
        for _ = 1, 10 do sounds.play('ns:sound', { x = 0, y = 0, z = 0 }) end
        if event.player == 1 then error('boom') end
    end)";
    let mut host = with_quotas(10, 10, &[("ns:a", source)]);
    host.push(joined(1));
    host.push(joined(2));
    assert_eq!(run(&mut host).commands.len(), 10);
}

/// What is asked while actions are decided has its own account: past it, an action is refused before its script is
/// asked, and the pack's events go on. A refusal itself counts for nothing.
#[test]
fn decisions_past_their_commands_are_refused_until_the_next_tick() {
    let source = "blocks.on_breaking(function(event)
        players.tell(event.player, 'seen')
        print('asked')
    end)
    players.on_joined(function() print('joined') end)";
    let mut host = with_quotas(3, 1000, &[("ns:a", source)]);
    host.push(joined(1));
    for _ in 0..3 {
        assert_eq!(host.decide(Flat, &breaking(7)).1, None);
    }
    let (_, refused) = host.decide(Flat, &breaking(7));
    assert_eq!(refused.expect("past them").why, "");
    let tick = run(&mut host);
    assert_eq!(printed(&tick), ["asked", "asked", "asked", "joined"]);
    assert_eq!(tick.commands.len(), 3);
    assert_eq!(host.decide(Flat, &breaking(7)).1, None);

    let refuses = "blocks.on_breaking(function() blocks.refuse('kept') end)";
    let mut host = with_quotas(3, 1000, &[("ns:a", refuses)]);
    for _ in 0..10 {
        let (_, refused) = host.decide(Flat, &breaking(9));
        assert_eq!(refused.expect("refused").why, "kept");
    }
}

/// The events of a noisy script never close what the pack protects.
#[test]
fn a_debt_of_events_leaves_decisions_open() {
    let source = format!("{ASKS_THAT_MANY} blocks.on_breaking(function() end)");
    let mut host = with_quotas(10, 10, &[("ns:a", source.as_str())]);
    host.push(joined(60));
    run(&mut host);
    assert!(host.owes());
    assert_eq!(host.decide(Flat, &breaking(7)).1, None);
}

/// A reload pays no debt, and the upgrade that the new scripts wait for is not held back by one.
#[test]
fn a_debt_outlives_a_reload_and_holds_no_upgrade_back() {
    let mut old = with_quotas(10, 1000, &[("ns:a", ASKS_THAT_MANY)]);
    old.push(joined(35));
    old.push(joined(1));
    run(&mut old);

    let source = format!("{ASKS_THAT_MANY} storage.on_upgrade(function() print('upgraded') end)");
    let mut new = with_quotas(10, 1000, &[]);
    new.expect_data("ns:a", 1);
    new.load("ns:a", &source).expect("loads");
    assert_eq!(new.take_over(&mut old), []);
    let tick = run(&mut new);
    assert_eq!((printed(&tick), tick.commands.len()), (vec!["upgraded"], 0));
    assert_eq!(ticks(&mut new, 2), [0, 1]);
}

/// What is asked as blocks give is counted apart too: past it the pack is not asked, another is, and what the pack
/// protects is as open as before.
#[test]
fn a_pack_past_its_commands_is_not_asked_what_a_block_gives() {
    let noisy = "items.on_block_gives(function(event)
        items.give_more('ns:noisy', 1)
        players.tell(7, 'seen')
    end)
    blocks.on_breaking(function() end)";
    let quiet = "items.on_block_gives(function() items.give_more('ns:quiet', 1) end)";
    let mut host = with_quotas(2, 1000, &[("noisy:a", noisy), ("quiet:a", quiet)]);
    for _ in 0..2 {
        assert_eq!(given(&mut host), ["ns:noisy", "ns:quiet"]);
    }
    assert_eq!(given(&mut host), ["ns:quiet"]);
    assert_eq!(host.decide(Flat, &breaking(7)).1, None);
    assert_eq!(run(&mut host).commands.len(), 2);
    assert_eq!(given(&mut host), ["ns:noisy", "ns:quiet"]);
}

/// Once all packs together asked for what a tick has, no script is asked of the next block.
#[test]
fn past_the_commands_of_a_tick_blocks_give_what_the_packs_say() {
    let source = "items.on_block_gives(function() players.tell(7, 'seen') end)";
    let mut host = with_quotas(1000, 2, &[("ns:a", source)]);
    for _ in 0..5 {
        given(&mut host);
    }
    let tick = run(&mut host);
    assert_eq!((tick.commands.len(), tick.not_asked), (2, 3));
}

/// Noisy packs whose old events each spend a whole tick, or a few of them do: a quiet one with a new event waits a tick
/// for each of them at most, not until theirs have all run.
#[test]
fn a_new_event_never_waits_for_all_the_old_ones_of_noisy_packs() {
    let heavy = "players.on_joined(function()
        for _ = 1, 64 do items.craft(7, 'ns:made', 1) end
    end)";
    let light = "players.on_joined(function()
        for _ = 1, 64 do sounds.play('ns:sound', { x = 0, y = 0, z = 0 }) end
    end)";
    let quiet = "players.on_left(function() print('here') end)";
    for (noisy, packs) in [(heavy, 2), (light, 4), (heavy, 6)] {
        let mut host = host(Limits::default());
        for number in 0..packs {
            host.load(&format!("noisy_{number}:a"), noisy)
                .expect("loads");
        }
        host.load("quiet:a", quiet).expect("loads");
        for _ in 0..100 {
            host.push(joined(1));
        }
        host.push(Event::PlayersLeft(PlayersLeftEvent { player: 7 }));
        let waited = (1..=100).find(|_| printed(&run(&mut host)) == ["here"]);
        let waited = waited.unwrap_or_else(|| panic!("never beside {packs} noisy packs"));
        assert!(
            waited <= packs + 1,
            "{waited} ticks beside {packs} noisy packs"
        );
    }
}

/// The same for the steps: scripts that spend all of a tick's leave the next tick to who had none.
#[test]
fn a_new_event_never_waits_for_all_the_costly_ones() {
    let mut host = host(Limits {
        tick_steps: 100_000,
        ..Limits::default()
    });
    let costly = "players.on_joined(function() for _ = 1, 20000 do end end)";
    for number in 0..3 {
        host.load(&format!("costly_{number}:a"), costly)
            .expect("loads");
    }
    let quiet = "players.on_left(function() print('here') end)";
    host.load("quiet:a", quiet).expect("loads");
    for _ in 0..50 {
        host.push(joined(1));
    }
    host.push(Event::PlayersLeft(PlayersLeftEvent { player: 7 }));
    let waited = (1..=100).find(|_| printed(&run(&mut host)) == ["here"]);
    assert!(waited.is_some_and(|ticks| ticks <= 4), "{waited:?}");
}

/// What is asked as creatures are struck is not taken from the edits, as their steps are not.
#[test]
fn commands_about_creatures_are_not_taken_from_the_edits() {
    let source = "creatures.on_harming(function() players.tell(7, 'struck') end)
        blocks.on_breaking(function() end)";
    let mut host = with_quotas(1, 1, &[("ns:a", source)]);
    let harming = harming();
    assert_eq!(host.decide(Flat, &harming).1, None);
    assert!(host.decide(Flat, &harming).1.is_some(), "its own are spent");
    assert_eq!(host.decide(Flat, &breaking(7)).1, None);
}

/// Several packs that each ask for more than their share, at every decision they are given: all together they are made
/// what a tick has, and what they owe stays within one event each, however long it lasts.
#[test]
fn noisy_decisions_never_owe_more_and_more() {
    let asks = "for _ = 1, 64 do items.craft(7, 'ns:made', 1) end";
    let mut host = host(Limits::default());
    for hook in [
        "blocks.on_breaking",
        "blocks.on_placing",
        "containers.on_putting",
        "items.on_taking_off",
    ] {
        let pack = hook.replace('.', "_");
        host.load(
            &format!("{pack}:a"),
            &format!("{hook}(function() {asks} end)"),
        )
        .expect("loads");
    }
    let events = [
        breaking(7),
        Event::BlocksPlacing(BlocksPlacingEvent {
            player: 7,
            at: Pos {
                x: 4,
                y: 0,
                z: -4,
                realm: None,
            },
            block: "ns:block".to_owned(),
        }),
        putting(1),
        Event::ItemsTakingOff(ItemsTakingOffEvent {
            player: 7,
            item: "ns:ring".to_owned(),
            place: "ns:finger".to_owned(),
            slot: 8194,
        }),
    ];
    let made: Vec<usize> = (0..100)
        .map(|_| {
            for event in events.iter().chain(&events) {
                host.decide(Flat, event);
            }
            run(&mut host).commands.len()
        })
        .collect();
    // Of those that count for 16, a tick has 64: each of the four may be one event of 64 past it.
    assert!(made.iter().sum::<usize>() <= (100 + 4) * 64, "{made:?}");
    // Nor is any of them kept from asking.
    assert!(made.iter().sum::<usize>() >= 90 * 64, "{made:?}");
    let paid = (1..=100).find(|_| {
        run(&mut host);
        !host.owes()
    });
    assert!(paid.is_some_and(|ticks| ticks <= 5), "{paid:?}");
}

/// Packs that decide the same thing: one that spends what all of them have leaves the others their share.
#[test]
fn a_noisy_pack_closes_no_decision_of_another() {
    let noisy = "blocks.on_breaking(function(event)
        if event.player == 1 then for _ = 1, 20 do players.tell(1, 'seen') end end
    end)";
    let quiet = "blocks.on_placing(function() players.tell(7, 'placed') end)";
    let mut host = with_quotas(1000, 20, &[("noisy:a", noisy), ("quiet:a", quiet)]);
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
    assert_eq!(host.decide(Flat, &breaking(1)).1, None);
    assert!(host.decide(Flat, &breaking(7)).1.is_some(), "it spent all");
    // Half of the twenty, though all of them are spent.
    for _ in 0..10 {
        assert_eq!(host.decide(Flat, &placing).1, None);
    }
    assert!(
        host.decide(Flat, &placing).1.is_some(),
        "its share is spent"
    );
}
