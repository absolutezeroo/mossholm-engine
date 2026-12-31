//! The scripts asked about a creature or what a block gives: what they read meanwhile, and what is given back.

use game_content::blocks::Way;
use game_script::Guest;

use super::*;
use crate::creatures::tests::{field, shipped};
use crate::inventory::StackData;
use crate::scripts::ScriptSettings;

#[test]
fn a_script_reads_the_creature_it_is_asked_about() {
    let there = shipped();
    let mut world = field();
    let mut creatures = Creatures::default();
    let sheep = there.put(&mut creatures, &world, "sheep", 0, 0);
    let limits = ScriptSettings::default().limits;
    let guest = Guest::compile().expect("the guest compiles");
    let mut host = ScriptHost::new(&guest, limits, &[]).expect("a runtime");
    let source = r#"creatures.on_harming(function(e)
        assert(creatures.get(e.id).kind == e.kind)
        assert(creatures.gauge(e.id, "mossholm_survival:life") > 0)
        if e.harm == "ns:blow" then creatures.refuse() end
    end)"#;
    host.load("ns:test", source).expect("it loads");
    let view = Judged::default();
    {
        let mut view = view.0.lock().expect("not poisoned");
        view.blocks = Some(Arc::new(there.blocks.clone()));
        view.creature_kinds = Arc::new(there.kinds.clone());
    }
    let mut judge = ScriptJudge {
        host: Arc::new(Mutex::new(host)),
        view,
    };
    let harmed = Touching {
        player: game_protocol::PlayerId::FIRST,
        id: sheep,
        item: None,
        harm: Some("ns:blow"),
    };
    // One that fails to read refuses: both answers are looked at.
    let other = Touching {
        harm: Some("ns:other"),
        ..harmed
    };
    assert!(judge.lets_touch(&mut world, &mut creatures, &other));
    assert!(!judge.lets_touch(&mut world, &mut creatures, &harmed));
    assert!(creatures.seen(sheep, &there.kinds).is_some(), "given back");
    // No script decides uses.
    let used = Touching {
        harm: None,
        ..harmed
    };
    assert!(judge.lets_touch(&mut world, &mut creatures, &used));
    // Nothing is done to one that is gone: there is nothing to refuse.
    creatures.take_away(sheep).expect("there");
    assert!(judge.lets_touch(&mut world, &mut creatures, &harmed));
}

/// A stack of `count` of `item`, in the first slot.
fn holding(item: &str, count: u16) -> Inventory {
    Inventory::from_stored(vec![game_persistence::StoredStack {
        item: game_protocol::ItemId::new(1).expect("an id"),
        name: item.to_owned(),
        quantity: std::num::NonZeroU16::new(count).expect("some"),
        slot: 0,
        wear: 0,
        data: None,
        inside: Vec::new(),
    }])
}

fn seen(inventory: Inventory) -> Seen {
    Seen {
        entity: Entity::PLACEHOLDER,
        feet: (0, 0, 0),
        slot: Some(0),
        look: (0, 0),
        screen: None,
        inventory: Some(inventory),
        vitals: Vitals::default(),
        mode: None,
    }
}

/// The scripts read the world, what their mod kept on the block that is gone, and of the players the one who broke it,
/// as it is by now: none for a block that nobody broke.
#[test]
fn a_script_changes_what_a_block_gives() {
    let shipped = game_content::test_support::shipped();
    let item = |name: &str| shipped.items.id_of(name).expect("an item");
    let lost = "mossholm_survival:cobblestone";
    let found = "mossholm_survival:amber_lamp";
    let mut world = field();
    let limits = ScriptSettings::default().limits;
    let guest = Guest::compile().expect("the guest compiles");
    let mut host = ScriptHost::new(&guest, limits, &[]).expect("a runtime");
    let source = format!(
        r#"items.on_block_gives(function(event)
            assert(event.at.x == 1 and blocks.get(event.at))
            assert(#event.gives == 1 and event.gives[1].count == 2)
            if event.player then
                assert(event.way == "broken" and blocks.data(event.at) == 7)
                assert(#players.all() == 1 and items.count(event.player, "{lost}") == 5)
            else
                assert(event.way == "crushed" and blocks.data(event.at) == nil)
                assert(#players.all() == 0)
            end
            items.give_less("{lost}", 2)
            items.give_more("{found}", 3)
        end)"#
    );
    host.load("ns:test", &source).expect("it loads");
    let view = Judged::default();
    let breaker = game_protocol::PlayerId::FIRST;
    {
        let mut view = view.0.lock().expect("not poisoned");
        view.blocks = Some(Arc::new(shipped.registry.clone()));
        view.items = Arc::new(Items(shipped.items.clone()));
        // As they were when the frame began.
        for player in [breaker.get(), breaker.get() + 1] {
            view.players.insert(player, seen(holding(lost, 1)));
        }
    }
    let mut judge = ScriptJudge {
        host: Arc::new(Mutex::new(host)),
        view,
    };
    let at = game_voxel::BlockPos::new(1, 0, 1);
    let kept = game_script::stored_value(&game_content::blocks::ScriptParam::Int(7));
    let kept = StackData::with(None, "ns", Some(&kept)).expect("data");
    let (kept, now) = (Arc::from(kept.bytes()), holding(lost, 5));
    let stone = "mossholm_survival:stone";
    let by_itself = Giving {
        at,
        block: shipped.registry.id_of(stone).expect("a block"),
        way: Way::Crushed,
        breaker: None,
        tool: None,
        data: None,
    };
    let broken = Giving {
        way: Way::Broken,
        breaker: Some((breaker, &now)),
        data: Some(&kept),
        ..by_itself
    };
    for giving in [by_itself, broken] {
        let mut drawn = Drawn::from([(item(lost), 2)]);
        judge.change_gives(&mut world, &giving, &mut drawn);
        assert_eq!(drawn, Drawn::from([(item(found), 3)]), "{giving:?}");
        assert!(world.cell(at).is_some(), "given back");
        let view = judge.view.0.lock().expect("not poisoned");
        assert_eq!(view.players.len(), 2, "all the players are there again");
    }
}

/// Of the players, the script reads the one that walks over the stack, as it is now; the others and the stacks that lie
/// are there again after. Likewise of one whose grid closes. One that makes a recipe is read with what it holds by then.
#[test]
fn a_script_reads_who_picks_up_and_who_makes_as_they_are() {
    let shipped = game_content::test_support::shipped();
    let item = "mossholm_survival:amber_lamp";
    let recipe = "mossholm_survival:oak_planks";
    let mut world = field();
    let limits = ScriptSettings::default().limits;
    let guest = Guest::compile().expect("the guest compiles");
    let mut host = ScriptHost::new(&guest, limits, &[]).expect("a runtime");
    let source = format!(
        r#"ground.on_picking_up(function(e)
            assert(#players.all() == 1 and items.count(e.player, "{item}") == 5)
            assert(players.position(e.player).x == 3 and players.slot(e.player) == 2)
            if e.count == 9 then ground.refuse("too many") end
        end)
        ground.on_throwing(function(e)
            assert(#players.all() == 1 and items.count(e.player, "{item}") == 5)
            assert(players.position(e.player).x == 3 and e.from_slot == 2)
            if e.count == 9 then ground.refuse("too many") end
        end)
        items.on_crafting(function(e)
            assert(items.count(e.player, "{item}") == 5)
            assert(recipes.get(e.recipe).gives[1].item == "{recipe}")
            if e.times == 9 then items.refuse("too many") end
        end)"#
    );
    host.load("ns:test", &source).expect("it loads");
    let view = Judged::default();
    let who = game_protocol::PlayerId::FIRST;
    {
        let mut view = view.0.lock().expect("not poisoned");
        view.blocks = Some(Arc::new(shipped.registry.clone()));
        view.items = Arc::new(Items(shipped.items.clone()));
        let recipes = game_content::test_support::shipped_recipes();
        view.recipes = Arc::new(RecipeIndex::of(&recipes));
        for player in [who.get(), who.get() + 1] {
            view.players.insert(player, seen(holding(item, 1)));
        }
    }
    let mut judge = ScriptJudge {
        host: Arc::new(Mutex::new(host)),
        view,
    };
    let now = holding(item, 5);
    assert!(judge.decides_picking_up());
    // One that fails to read refuses: both answers are looked at.
    for (count, lets) in [(4, true), (9, false)] {
        let what = crate::inventory::Handled {
            id: game_protocol::LyingId(7),
            cell: game_voxel::BlockPos::new(1, 0, 1),
            item: item.to_owned(),
            count,
            source: None,
        };
        let picking = PickingUp {
            who: PlayerNow {
                entity: Entity::PLACEHOLDER,
                player: who,
                at: SimPos(game_voxel::SubBlockPos::from_block(
                    game_voxel::BlockPos::new(3, 0, 0),
                )),
                slot: Some(1),
                input: None,
                gauges: None,
                statuses: None,
                mode: None,
                inventory: &now,
            },
            what: &what,
            again: false,
        };
        let mut ground = GroundView::default();
        let answer = judge.lets_pick_up(&mut world, &mut ground, &picking);
        let expected = if lets { Answer::Lets } else { Answer::Refuses };
        assert_eq!(answer, expected, "{count}");
        // As a grid that closes asks: no request had the players looked at.
        let throwing = Throwing {
            player: who,
            from: Some(1),
            item,
            count: u16::try_from(count).expect("few"),
            inventory: &now,
            who: Some(picking.who),
            again: false,
        };
        assert_eq!(judge.lets_throw(&mut world, &throwing), expected, "{count}");
        let crafting = Crafting {
            player: who,
            recipe,
            times: u16::try_from(count).expect("few"),
            inventory: &now,
        };
        assert_eq!(judge.lets_craft(&mut world, &crafting), lets, "{count}");
        let view = judge.view.0.lock().expect("not poisoned");
        assert_eq!(view.players.len(), 2, "all the players are there again");
        let at = game_voxel::BlockPos::new(1, 0, 1);
        assert!(world.cell(at).is_some(), "given back");
    }
}

/// Who killed a creature is read as they are now, with what the mod kept on the one that is gone; what is added carries
/// data, as much as a stack and a tick take.
#[test]
fn a_script_changes_what_a_creature_leaves_and_adds_what_carries_data() {
    let there = shipped();
    let items = game_content::test_support::shipped().items;
    let item = |name: &str| items.id_of(name).expect("an item");
    let lost = "mossholm_survival:cobblestone";
    let found = "mossholm_survival:amber_lamp";
    let mut world = field();
    let mut creatures = Creatures::default();
    let other = there.put(&mut creatures, &world, "sheep", 0, 0);
    let limits = ScriptSettings::default().limits;
    let guest = Guest::compile().expect("the guest compiles");
    let mut host = ScriptHost::new(&guest, limits, &[]).expect("a runtime");
    let source = format!(
        r#"items.on_creature_gives(function(event)
            assert(event.kind == "ns:beast" and event.at.y == 3 and event.by_creature == nil)
            assert(creatures.get(event.id) == nil and creatures.data(event.id) == 7)
            assert(creatures.get({other}) and blocks.get({{ x = 1, y = 0, z = 1 }}))
            assert(#players.all() == 1 and items.count(event.by, "{lost}") == 5)
            assert(#event.gives == 1 and event.gives[1].count == 2 and event.item == "{lost}")
            items.give_less("{lost}", 1)
            items.give_more("{found}", 65, {{ of = event.id }}, {{ "a line" }})
            items.give_more("{found}", 1, string.rep("x", 200))
        end)"#,
        other = other.0
    );
    host.load("ns:test", &source).expect("it loads");
    let view = Judged::default();
    let who = game_protocol::PlayerId::FIRST;
    {
        let mut view = view.0.lock().expect("not poisoned");
        view.blocks = Some(Arc::new(there.blocks.clone()));
        view.creature_kinds = Arc::new(there.kinds.clone());
        view.items = Arc::new(Items(items.clone()));
        view.data_bytes = (100, 1000);
        view.players.insert(who.get(), seen(holding(lost, 1)));
    }
    let mut judge = ScriptJudge {
        host: Arc::new(Mutex::new(host)),
        view,
    };
    let kept = game_script::stored_value(&game_content::blocks::ScriptParam::Int(7));
    let kept = StackData::with(None, "ns", Some(&kept)).expect("data");
    let now = holding(lost, 5);
    let leaving = Leaving {
        id: CreatureId(99),
        kind: "ns:beast",
        cell: BlockPos::new(0, 3, 0),
        by: Some(PlayerNow {
            entity: Entity::PLACEHOLDER,
            player: who,
            at: SimPos::default(),
            slot: Some(0),
            input: None,
            gauges: None,
            statuses: None,
            mode: None,
            inventory: &now,
        }),
        with: Some(item(lost)),
        by_creature: None,
        data: Some(&kept),
    };
    let mut drawn = Drawn::from([(item(lost), 2)]);
    let carrying = judge.change_left(&mut world, &mut creatures, &leaving, &mut drawn);
    assert_eq!(drawn, Drawn::from([(item(lost), 1)]));
    // The second would carry more than a stack does.
    let [more] = &carrying[..] else {
        panic!("{carrying:?}");
    };
    assert_eq!((more.item, more.count), (item(found), 65));
    let data = StackData::new(Arc::clone(&more.data));
    assert!(data.compartment("ns").is_some() && data.label().is_some());
    assert!(creatures.seen(other, &there.kinds).is_some(), "given back");
    // A pack writes so much in a tick: past it, what carries nothing is given all the same.
    judge.view.0.lock().expect("not poisoned").data_bytes.1 = 0;
    let mut drawn = Drawn::from([(item(lost), 2)]);
    let carrying = judge.change_left(&mut world, &mut creatures, &leaving, &mut drawn);
    assert_eq!((drawn.get(&item(lost)), carrying.len()), (Some(&1), 0));
}
