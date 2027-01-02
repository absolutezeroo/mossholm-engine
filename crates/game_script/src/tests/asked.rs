//! What a player makes, throws and picks up, asked of the scripts before it is done.

use super::*;

fn crafting(recipe: &str, times: u32) -> Event {
    Event::ItemsCrafting(ItemsCraftingEvent {
        player: 7,
        recipe: recipe.to_owned(),
        times,
    })
}

fn throwing(from_slot: Option<u32>) -> Event {
    Event::GroundThrowing(GroundThrowingEvent {
        player: 7,
        from_slot,
        item: "ns:item".to_owned(),
        count: 4,
    })
}

fn picking_up(count: u32) -> Event {
    Event::GroundPickingUp(GroundPickingUpEvent {
        player: 7,
        id: u32::MAX,
        at: Pos {
            x: 1,
            y: 2,
            z: 3,
            realm: None,
        },
        item: "ns:item".to_owned(),
        count,
    })
}

fn drawing(item: &str) -> Event {
    Event::ItemsDrawing(ItemsDrawingEvent {
        player: 7,
        item: item.to_owned(),
    })
}

fn releasing(throws: Option<&str>, from_slot: Option<u32>) -> Event {
    Event::ItemsReleasing(ItemsReleasingEvent {
        player: 7,
        item: "ns:launcher".to_owned(),
        power: 60,
        throws: throws.map(str::to_owned),
        from_slot,
    })
}

/// What player 7 threw comes to the player or the creature.
fn striking(player: Option<u32>, creature: Option<u32>) -> Event {
    Event::ProjectilesStriking(ProjectilesStrikingEvent {
        projectile: "ns:dart".to_owned(),
        item: None,
        by: Some(7),
        at: Pos {
            x: 1,
            y: 2,
            z: 3,
            realm: None,
        },
        player,
        creature,
    })
}

/// Why each of `events` is refused, in turn; nothing for one that is not.
fn asked(host: &mut ScriptHost<Flat>, events: &[Event]) -> Vec<Option<String>> {
    let mut world = Some(Flat);
    let mut answers = Vec::new();
    for event in events {
        let lent = world.take().expect("the world comes back");
        let (back, refused) = host.decide(lent, event);
        world = back;
        answers.push(refused.map(|refused| refused.why));
    }
    answers
}

fn why(why: &str) -> Option<String> {
    Some(why.to_owned())
}

#[test]
fn a_script_refuses_a_recipe_a_throw_and_a_stack_picked_up() {
    let mut host = loaded(
        r#"items.on_crafting(function(e)
            assert(e.player == 7 and e.times == 3)
            if e.recipe == "ns:secret" then items.refuse("not learnt yet") end
        end)
        ground.on_throwing(function(e)
            assert(e.player == 7 and e.item == "ns:item" and e.count == 4)
            if e.from_slot == nil then ground.refuse("not out of a box") end
            if e.from_slot == 2 then ground.refuse() end
        end)
        ground.on_picking_up(function(e)
            assert(e.player == 7 and e.id == 4294967295 and e.at.y == 2 and e.item == "ns:item")
            if e.count > 1 then ground.refuse("too many") end
        end)"#,
    );
    for hook in [
        Hook::ItemsCrafting,
        Hook::GroundThrowing,
        Hook::GroundPickingUp,
    ] {
        assert!(host.decides(hook), "{hook:?}");
    }
    let events = [
        crafting("ns:plain", 3),
        crafting("ns:secret", 3),
        throwing(Some(1)),
        throwing(None),
        throwing(Some(2)),
        picking_up(1),
        picking_up(2),
    ];
    let expected = [
        None,
        why("not learnt yet"),
        None,
        why("not out of a box"),
        why(""),
        None,
        why("too many"),
    ];
    assert_eq!(asked(&mut host, &events), expected);
}

#[test]
fn a_script_refuses_what_is_drawn_let_go_of_and_about_to_strike() {
    let mut host = loaded(
        r#"items.on_drawing(function(e)
            assert(e.player == 7)
            if e.item == "ns:locked" then items.refuse("not yours") end
        end)
        items.on_releasing(function(e)
            assert(e.player == 7 and e.item == "ns:launcher" and e.power == 60)
            if e.throws == nil then items.refuse("nothing leaves") end
            if e.from_slot == 3 then items.refuse(e.throws) end
        end)
        projectiles.on_striking(function(e)
            assert(e.projectile == "ns:dart" and e.item == nil and e.by == 7 and e.at.z == 3)
            if e.player == 8 then projectiles.refuse("a friend") end
            if e.creature then projectiles.refuse() end
        end)"#,
    );
    for hook in [
        Hook::ItemsDrawing,
        Hook::ItemsReleasing,
        Hook::ProjectilesStriking,
    ] {
        assert!(host.decides(hook), "{hook:?}");
    }
    let events = [
        drawing("ns:launcher"),
        drawing("ns:locked"),
        releasing(Some("ns:dart"), Some(1)),
        releasing(Some("ns:dart"), None),
        releasing(None, None),
        releasing(Some("ns:dart"), Some(3)),
        striking(Some(9), None),
        striking(Some(8), None),
        striking(None, Some(4)),
    ];
    let expected = [
        None,
        why("not yours"),
        None,
        None,
        why("nothing leaves"),
        why("ns:dart"),
        None,
        why("a friend"),
        why(""),
    ];
    assert_eq!(asked(&mut host, &events), expected);
}

/// A volley comes to many: however much that costs, what players do and their blows on creatures are still judged.
#[test]
fn what_flies_costs_nothing_of_what_players_do() {
    let mut host = host(Limits {
        tick_steps: 1,
        ..Limits::default()
    });
    let source = "projectiles.on_striking(function() end)
        items.on_releasing(function() end)
        ground.on_picking_up(function() end)";
    host.load("ns:test", source).expect("loads");
    assert_eq!(host.decide(Flat, &striking(Some(8), None)).1, None);
    let (_, refused) = host.decide(Flat, &striking(Some(9), None));
    assert!(refused.expect("nothing is left for it").not_asked);
    for event in [releasing(None, None), picking_up(1)] {
        assert_eq!(host.decide(Flat, &event).1, None, "{event:?}");
    }
}

/// One refusal is enough, whichever script says it, and those after it are not asked.
#[test]
fn of_two_scripts_that_disagree_the_one_that_refuses_wins() {
    let mut host = host(Limits::default());
    for (name, source) in [
        ("ns:one", "ground.on_picking_up(function() end)"),
        (
            "ns:two",
            r#"ground.on_picking_up(function() ground.refuse("no") end)"#,
        ),
        (
            "ns:three",
            r#"ground.on_picking_up(function() ground.refuse("never said") end)"#,
        ),
    ] {
        host.load(name, source).expect("loads");
    }
    assert_eq!(asked(&mut host, &[picking_up(1)]), [why("no")]);
}

/// One that fails as it decides refuses that action alone: the others are still asked about.
#[test]
fn a_script_that_fails_refuses_what_it_was_asked() {
    let mut host = loaded(
        r#"items.on_crafting(function(e) error("broken") end)
        ground.on_picking_up(function(e) if e.count == 1 then error("broken") end end)
        ground.on_throwing(function() end)"#,
    );
    let events = [
        crafting("ns:plain", 1),
        throwing(Some(1)),
        picking_up(1),
        picking_up(2),
        crafting("ns:plain", 1),
    ];
    let answers = asked(&mut host, &events);
    assert_eq!(answers, [why(""), None, why(""), None, why("")]);
}

/// What a decision reads may have changed as it is written: none writes data, and its refusal stands.
#[test]
fn deciding_about_a_stack_writes_nothing() {
    let mut host = loaded(
        r#"ground.on_picking_up(function(e)
            items.set_data(e.player, 1, "seen")
            ground.refuse("kept")
        end)"#,
    );
    let answers = asked(&mut host, &[picking_up(1)]);
    assert_eq!(answers, [why("kept")]);
    assert!(run(&mut host).commands.is_empty());
}

/// A heap to walk over asks about each of its stacks: however much that costs, what players do is still judged.
#[test]
fn what_picking_up_costs_is_not_taken_from_what_players_do() {
    let mut host = host(Limits {
        tick_steps: 1,
        ..Limits::default()
    });
    let source = "ground.on_picking_up(function() end)
        ground.on_throwing(function() end)
        creatures.on_using(function() end)";
    host.load("ns:test", source).expect("loads");
    let (_, first) = host.decide(Flat, &picking_up(1));
    assert_eq!(first, None);
    let (_, refused) = host.decide(Flat, &picking_up(1));
    let refused = refused.expect("nothing is left for it");
    assert_eq!((refused.why.as_str(), refused.not_asked), ("", true));
    // Nor from the questions about creatures, which are asked many at a time as well.
    let using = Event::CreaturesUsing(CreaturesUsingEvent {
        player: 7,
        id: 1,
        kind: "ns:kind".to_owned(),
        at: Pos {
            x: 1,
            y: 2,
            z: 3,
            realm: None,
        },
        item: None,
    });
    for event in [throwing(Some(1)), using] {
        assert_eq!(host.decide(Flat, &event).1, None, "{event:?}");
    }
    run(&mut host);
    assert_eq!(host.decide(Flat, &picking_up(1)).1, None, "the next tick");
}

/// A pack that asked for all it may is not asked again in the tick: that is no answer of its own.
#[test]
fn a_refusal_is_told_from_a_question_that_was_not_asked() {
    let mut host = host(Limits {
        pack_tick_commands: 1,
        ..Limits::default()
    });
    let source = r#"ground.on_picking_up(function(e)
        players.tell(e.player, "a line")
        if e.count == 2 then ground.refuse("kept") end
    end)"#;
    host.load("ns:test", source).expect("loads");
    let answers = [2, 1].map(|count| {
        let (_, refused) = host.decide(Flat, &picking_up(count));
        refused.map(|refused| (refused.why, refused.not_asked))
    });
    let expected = [
        Some(("kept".to_owned(), false)),
        Some((String::new(), true)),
    ];
    assert_eq!(answers, expected);
}

/// Refusing is an answer: said from anywhere else, the server is left to refuse it.
#[test]
fn refusing_when_nothing_is_asked_is_left_to_the_server() {
    let mut host = loaded(r#"ground.on_thrown(function() ground.refuse("late") end)"#);
    host.push(Event::GroundThrown(GroundThrownEvent {
        player: 7,
        id: 1,
        at: Pos {
            x: 1,
            y: 2,
            z: 3,
            realm: None,
        },
        item: "ns:item".to_owned(),
        count: 1,
    }));
    let tick = run(&mut host);
    assert!(matches!(
        tick.commands.as_slice(),
        [Asked {
            command: Command::GroundRefuse(_),
            ..
        }]
    ));
}
