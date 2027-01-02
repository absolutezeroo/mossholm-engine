//! What scripts make of what a block or a creature gives: each in its turn, and never less than the packs say because one
//! fails.

use super::*;
use crate::limits::MOST_STACKS;

/// A block that gives so many of each item, broken by the player 7.
fn giving(gives: &[(&str, u32)]) -> ItemsBlockGivesEvent {
    let gives = gives.iter().map(|&(item, count)| Stack {
        item: item.to_owned(),
        count,
        wear: 0,
    });
    ItemsBlockGivesEvent {
        player: Some(7),
        at: Pos {
            x: 4,
            y: 0,
            z: -4,
            realm: None,
        },
        block: "ns:block".to_owned(),
        way: "broken".to_owned(),
        tool: Some("ns:tool".to_owned()),
        gives: gives.collect(),
    }
}

/// How many of an item a stack holds: 64, one of a tool; nothing for the item no pack has.
fn size(item: &str) -> Option<u32> {
    match item {
        "ns:none" => None,
        "ns:tool" => Some(1),
        _ => Some(64),
    }
}

/// What the scripts of `host` make of `gives`.
fn given(host: &mut ScriptHost<Flat>, gives: &[(&str, u32)]) -> Vec<(String, u32)> {
    let (world, given) = host.give(Flat, giving(gives), size);
    assert!(world.is_some(), "the world comes back");
    given.into_iter().map(|of| (of.item, of.count)).collect()
}

fn are(gives: &[(&str, u32)]) -> Vec<(String, u32)> {
    let gives = gives.iter().map(|&(item, count)| (item.to_owned(), count));
    gives.collect()
}

fn with(sources: &[&str]) -> ScriptHost<Flat> {
    let mut host = host(Limits::default());
    for (number, source) in sources.iter().enumerate() {
        let source = format!("items.on_block_gives(function(event) {source} end)");
        host.load(&format!("ns:script_{number}"), &source)
            .expect("loads");
    }
    host
}

#[test]
fn a_script_reads_what_a_block_gives_and_who_broke_it() {
    let mut host = with(&[r#"
        assert(event.player == 7 and event.at.x == 4 and event.at.z == -4)
        assert(event.block == "ns:block" and event.way == "broken" and event.tool == "ns:tool")
        assert(#event.gives == 1 and event.gives[1].item == "ns:a" and event.gives[1].count == 2)
        assert(blocks.get(event.at) == "ns:block" and players.held(event.player) == "ns:item")
        assert(not pcall(function() event.gives[1].count = 9 end))
        items.give_more("ns:b", 1)
    "#]);
    assert!(host.hears(Hook::ItemsBlockGives));
    assert_eq!(
        given(&mut host, &[("ns:a", 2)]),
        are(&[("ns:a", 2), ("ns:b", 1)])
    );
    assert_eq!(run(&mut host).failures, []);

    // Nobody broke it, with nothing, and it gives nothing: a script may still add to it.
    let mut host = with(&[r#"
        assert(event.player == nil and event.tool == nil and #event.gives == 0)
        items.give_more("ns:b", 1)
    "#]);
    let by_itself = ItemsBlockGivesEvent {
        player: None,
        tool: None,
        ..giving(&[])
    };
    let (_, given) = host.give(Flat, by_itself, size);
    assert_eq!(given.len(), 1);
}

/// Two mods add up, whatever each knows of the other.
#[test]
fn each_script_is_given_what_those_before_it_left() {
    let double = r#"for _, of in event.gives do items.give_more(of.item, of.count) end"#;
    let mut host = with(&[double, r#"items.give_less("ns:a", 1)"#, double]);
    assert_eq!(
        given(&mut host, &[("ns:a", 2), ("ns:b", 1)]),
        are(&[("ns:a", 6), ("ns:b", 4)])
    );
}

/// A broken mod never costs a player what the packs give: its own changes are lost, those of the others stay.
#[test]
fn a_script_that_fails_changes_nothing_and_the_others_are_asked() {
    for fault in ["error('boom')", "while true do end"] {
        let failing = format!(r#"items.give_less("ns:a", 2) {fault}"#);
        let more = r#"items.give_more("ns:a", 1)"#;
        let mut host = with(&[&failing, more]);
        assert_eq!(given(&mut host, &[("ns:a", 2)]), are(&[("ns:a", 3)]));
        let failures = run(&mut host).failures;
        assert_eq!(failures.len(), 1, "after {fault}");
        assert!(!failures[0].stopped, "it goes on, after {fault}");
        // Loaded again or not yet, the block gives.
        assert_eq!(given(&mut host, &[("ns:a", 2)]), are(&[("ns:a", 3)]));
    }
}

#[test]
fn a_script_stopped_for_good_changes_nothing() {
    let mut host = host(strict());
    let source = r#"items.on_block_gives(function(event)
        items.give_less("ns:a", 1)
        if event.gives[1].count == 9 then error("no") end
    end)"#;
    host.load("ns:test", source).expect("loads");
    assert_eq!(given(&mut host, &[("ns:a", 5)]), are(&[("ns:a", 4)]));
    assert_eq!(given(&mut host, &[("ns:a", 9)]), are(&[("ns:a", 9)]));
    assert!(!host.hears(Hook::ItemsBlockGives));
    assert_eq!(given(&mut host, &[("ns:a", 5)]), are(&[("ns:a", 5)]));
}

/// Whatever a script asks, one block gives a bounded heap; what a pack gives past it is the pack's.
#[test]
fn what_scripts_add_is_bounded() {
    let most = 64 * MOST_STACKS;
    let mut host = with(&[r#"for _ = 1, 60 do items.give_more("ns:a", 65535) end"#]);
    assert_eq!(given(&mut host, &[]), are(&[("ns:a", most)]));
    assert_eq!(given(&mut host, &[("ns:a", 1)]), are(&[("ns:a", most)]));
    assert_eq!(given(&mut host, &[("ns:a", 9000)]), are(&[("ns:a", 9000)]));
    // In stacks, not in items, and all of them together.
    let mut host = with(&[r#"
        items.give_more("ns:tool", 65535)
        items.give_more("ns:a", 1)
    "#]);
    assert_eq!(given(&mut host, &[]), are(&[("ns:tool", MOST_STACKS)]));
    assert_eq!(
        given(&mut host, &[("ns:b", 65)]),
        are(&[("ns:b", 65), ("ns:tool", MOST_STACKS - 2)])
    );
    let mut host = with(&[r#"for of = 1, 60 do items.give_more("ns:item_" .. of, 1) end"#]);
    let stacks = usize::try_from(MOST_STACKS).expect("few");
    assert_eq!(given(&mut host, &[]).len(), stacks);

    let mut host = with(&[r#"items.give_less("ns:a", 65535)"#]);
    assert_eq!(
        given(&mut host, &[("ns:a", 3), ("ns:b", 1)]),
        are(&[("ns:b", 1)])
    );
    for count in ["0", "-1", "1.5", "65536", "0/0", "nil"] {
        let mut host = with(&[&format!(r#"items.give_more("ns:a", {count})"#)]);
        assert_eq!(
            given(&mut host, &[("ns:a", 1)]),
            are(&[("ns:a", 1)]),
            "{count}"
        );
        assert_eq!(run(&mut host).failures.len(), 1, "{count}");
    }
}

/// An item of no pack is left to the server, which refuses it as any command: the rest is made.
#[test]
fn an_unknown_item_and_what_answers_something_else_are_commands() {
    let mut host = with(&[r#"
        items.give_more("ns:none", 1)
        items.give_more("ns:a", 1)
        items.refuse("no")
        players.tell(7, "found")
    "#]);
    assert_eq!(given(&mut host, &[("ns:a", 1)]), are(&[("ns:a", 2)]));
    assert!(host.decided());
    let asked = run(&mut host).commands;
    let asked: Vec<&Command> = asked.iter().map(|asked| &asked.command).collect();
    assert!(
        matches!(
            asked[..],
            [
                Command::ItemsRefuse(_),
                Command::PlayersTell(_),
                Command::ItemsGiveMore(_)
            ]
        ),
        "{asked:?}"
    );

    // From any other handler they are commands too.
    let mut host = loaded(r#"blocks.on_broken(function() items.give_more("ns:a", 1) end)"#);
    host.push(broken(7));
    let asked = run(&mut host).commands;
    assert!(matches!(asked[0].command, Command::ItemsGiveMore(_)));
}

/// What was to go with a stack that is not made must not go without it.
#[test]
fn a_script_that_writes_data_there_changes_nothing() {
    for writes in [
        r#"ground.drop(event.at, "ns:a", 1, { n = 1 })"#,
        r#"transactions.open("tag")"#,
    ] {
        let mut host = with(&[&format!(r#"items.give_less("ns:a", 1) {writes}"#)]);
        assert_eq!(given(&mut host, &[("ns:a", 1)]), are(&[("ns:a", 1)]));
        let tick = run(&mut host);
        assert!(tick.commands.is_empty(), "{writes}: {:?}", tick.commands);
        assert_eq!(tick.lines.len(), 1, "{writes}: {:?}", tick.lines);
    }
}

/// A thousand blocks that fall at once give all the same, and leave the players' own actions their judge.
#[test]
fn past_a_ticks_steps_blocks_give_what_the_packs_say() {
    let mut host = host(Limits {
        tick_steps: 1,
        ..Limits::default()
    });
    let source = r#"items.on_block_gives(function() items.give_more("ns:a", 1) end)
        blocks.on_breaking(function() end)"#;
    host.load("ns:test", source).expect("loads");
    assert_eq!(given(&mut host, &[("ns:a", 1)]), are(&[("ns:a", 2)]));
    for _ in 0..3 {
        assert_eq!(given(&mut host, &[("ns:a", 1)]), are(&[("ns:a", 1)]));
    }
    assert_eq!(host.decide(Flat, &breaking(7)).1, None);
    assert_eq!(run(&mut host).not_asked, 3);
    // The next tick has its steps again.
    assert_eq!(given(&mut host, &[("ns:a", 1)]), are(&[("ns:a", 2)]));
    assert_eq!(run(&mut host).not_asked, 0);
}

/// The one that takes away what another adds is asked of the same blocks as it.
#[test]
fn every_script_answers_for_a_block_or_none() {
    let mut host = host(Limits {
        tick_steps: 1,
        ..Limits::default()
    });
    for (name, change) in [("ns:first", "give_more"), ("ns:second", "give_less")] {
        let source = format!("items.on_block_gives(function() items.{change}('ns:a', 1) end)");
        host.load(name, &source).expect("loads");
    }
    for _ in 0..2 {
        assert_eq!(given(&mut host, &[("ns:a", 5)]), are(&[("ns:a", 5)]));
    }
    assert_eq!(run(&mut host).not_asked, 1);
    let counted = host.take_stats(None).into_iter().map(|of| of.events);
    assert_eq!(counted.collect::<Vec<_>>(), [1, 1]);
}

/// What was given to be made with data or a tooltip: the pack, the item, how many and in how many stacks.
type Carried = Vec<(String, String, u32, u32)>;

/// What the scripts of `host` make of `gives`, and what they add that carries something, `takes` of them at most.
fn carried(
    host: &mut ScriptHost<Flat>,
    gives: &[(&str, u32)],
    takes: usize,
) -> (Vec<(String, u32)>, Carried) {
    let mut all = Carried::new();
    let giving = Event::ItemsBlockGives(giving(gives));
    let (_, given) = host.change_gives(Flat, giving, size, |pack, more, stacks| {
        let takes = all.len() < takes;
        if takes {
            all.push((pack.to_owned(), more.item.clone(), more.count, stacks));
        }
        takes
    });
    let given = given.into_iter().map(|of| (of.item, of.count)).collect();
    (given, all)
}

/// Beside the rest: the next script neither reads it nor takes it away, and it counts in the bound.
#[test]
fn what_a_script_adds_with_data_is_kept_apart() {
    let mut host = with(&[
        r#"items.give_more("ns:a", 65, { by = "one" })
        items.give_more("ns:b", 1, nil, { "a line" })
        items.give_more("ns:b", 1, nil, nil, 0.5)
        items.give_more("ns:b", 2)"#,
        r#"assert(#event.gives == 1 and event.gives[1].item == "ns:b" and event.gives[1].count == 2)
        items.give_less("ns:a", 65)
        items.give_more("ns:tool", 65535)"#,
    ]);
    let of = |item: &str, count, stacks| ("ns".to_owned(), item.to_owned(), count, stacks);
    let (given, kept) = carried(&mut host, &[], usize::MAX);
    assert_eq!(
        kept,
        [of("ns:a", 65, 2), of("ns:b", 1, 1), of("ns:b", 1, 1)]
    );
    // Four stacks carry something, one is of the packs' kind.
    assert_eq!(given, are(&[("ns:b", 2), ("ns:tool", MOST_STACKS - 5)]));
    assert_eq!(run(&mut host).failures, []);

    let mut host = with(&[
        r#"for _ = 1, 60 do items.give_more("ns:tool", 9, 1) end items.give_more("ns:a", 1)"#,
    ]);
    let (given, kept) = carried(&mut host, &[("ns:b", 1)], usize::MAX);
    assert_eq!(kept, [of("ns:tool", 9, 9), of("ns:tool", 6, 6)]);
    assert_eq!(given, are(&[("ns:b", 1)]));
}

/// What the server does not take is refused as any command, and the rest is made.
#[test]
fn what_cannot_carry_that_much_is_left_to_the_server() {
    let mut host = with(&[r#"
        items.give_more("ns:a", 1, { n = 1 })
        items.give_more("ns:a", 1, { n = 2 })
        items.give_more("ns:b", 1)
    "#]);
    let (given, kept) = carried(&mut host, &[], 1);
    assert_eq!((given, kept.len()), (are(&[("ns:b", 1)]), 1));
    let asked = run(&mut host).commands;
    assert!(
        matches!(
            asked[..],
            [Asked {
                command: Command::ItemsGiveMore(_),
                ..
            }]
        ),
        "{asked:?}"
    );
}

/// A bad tooltip or a value that cannot be kept is a fault: that script changes nothing.
#[test]
fn a_bad_tooltip_or_value_changes_nothing() {
    for more in [
        r#"items.give_more("ns:a", 1, nil, "a line")"#,
        r#"items.give_more("ns:a", 1, nil, { "1", "2", "3", "4", "5" })"#,
        r#"items.give_more("ns:a", 1, nil, nil, "full")"#,
        r#"items.give_more("ns:a", 1, function() end)"#,
    ] {
        let mut host = with(&[&format!(r#"items.give_less("ns:a", 1) {more}"#)]);
        let (given, kept) = carried(&mut host, &[("ns:a", 2)], usize::MAX);
        assert_eq!(given, are(&[("ns:a", 2)]), "{more}");
        assert_eq!((kept, run(&mut host).failures.len()), (vec![], 1), "{more}");
    }
}

/// A creature that dies, of a blow or not, is asked about as a block is, from the same steps.
#[test]
fn a_script_changes_what_a_creature_leaves() {
    let mut host = host(Limits {
        tick_steps: 1,
        ..Limits::default()
    });
    let source = r#"items.on_creature_gives(function(event)
        assert(event.id == 9 and event.kind == "ns:beast" and event.at.y == 2)
        assert(event.by == 7 and event.item == "ns:tool" and event.by_creature == nil)
        assert(#event.gives == 1 and event.gives[1].count == 2)
        items.give_less("ns:a", 1)
        items.give_more("ns:b", 1, { of = event.id }, { "a line" })
    end)
    items.on_block_gives(function() items.give_more("ns:a", 1) end)"#;
    host.load("ns:test", source).expect("loads");
    let dies = || {
        Event::ItemsCreatureGives(ItemsCreatureGivesEvent {
            id: 9,
            kind: "ns:beast".to_owned(),
            at: Pos {
                x: 1,
                y: 2,
                z: 3,
                realm: None,
            },
            by: Some(7),
            item: Some("ns:tool".to_owned()),
            by_creature: None,
            gives: giving(&[("ns:a", 2)]).gives,
        })
    };
    assert!(host.hears(Hook::ItemsCreatureGives));
    let mut kept = 0;
    let (_, left) = host.change_gives(Flat, dies(), size, |_, more, _| {
        kept += more.count;
        true
    });
    assert_eq!((left.len(), left[0].count, kept), (1, 1, 1));
    // The steps of the tick are spent: neither is asked.
    let (_, untouched) = host.change_gives(Flat, dies(), size, |_, _, _| true);
    assert_eq!(untouched[0].count, 2);
    assert_eq!(given(&mut host, &[("ns:a", 2)]), are(&[("ns:a", 2)]));
    let tick = run(&mut host);
    assert_eq!((tick.failures, tick.not_asked), (vec![], 2));
}
