//! The scripts asked about a creature or what a block gives: what they read meanwhile, and what is given back.

use game_script::Guest;

use super::*;
use crate::creatures::tests::{field, shipped};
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
    // Allowed first: a script that fails to read refuses everything from then on.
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

/// A block that nobody broke: the scripts read the world, and no player.
#[test]
fn a_script_changes_what_a_block_gives() {
    let shipped = game_content::test_support::shipped();
    let item = |name: &str| shipped.items.id_of(name).expect("an item");
    let (lost, found) = (
        "mossholm_survival:cobblestone",
        "mossholm_survival:amber_lamp",
    );
    let mut world = field();
    let limits = ScriptSettings::default().limits;
    let guest = Guest::compile().expect("the guest compiles");
    let mut host = ScriptHost::new(&guest, limits, &[]).expect("a runtime");
    let source = format!(
        r#"items.on_block_gives(function(event)
            assert(event.player == nil and #players.all() == 0 and event.way == "crushed")
            assert(event.at.x == 1 and blocks.get(event.at))
            assert(#event.gives == 1 and event.gives[1].count == 2)
            items.give_less("{lost}", 2)
            items.give_more("{found}", 3)
        end)"#
    );
    host.load("ns:test", &source).expect("it loads");
    let view = Judged::default();
    {
        let mut view = view.0.lock().expect("not poisoned");
        view.blocks = Some(Arc::new(shipped.registry.clone()));
        view.items = Arc::new(Items(shipped.items.clone()));
    }
    let mut judge = ScriptJudge {
        host: Arc::new(Mutex::new(host)),
        view,
    };
    let at = game_voxel::BlockPos::new(1, 0, 1);
    let giving = Giving {
        at,
        block: shipped
            .registry
            .id_of("mossholm_survival:stone")
            .expect("a block"),
        way: game_content::blocks::Way::Crushed,
        breaker: None,
        tool: None,
    };
    let mut drawn = Drawn::from([(item(lost), 2)]);
    judge.change_gives(&mut world, &giving, &mut drawn);
    assert_eq!(drawn, Drawn::from([(item(found), 3)]));
    assert!(world.cell(at).is_some(), "given back");
}
