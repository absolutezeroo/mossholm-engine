use super::*;

fn today(content: &str, blocks: &str, fluid_rest: &str) -> Today {
    Today {
        content: content.to_owned(),
        blocks: blocks.to_owned(),
        fluid_rest: fluid_rest.to_owned(),
    }
}

fn kept(content: &str, blocks: Option<&str>, fluid_rest: Option<&str>) -> Kept {
    Kept {
        content: Some(content.to_owned()),
        blocks: blocks.map(str::to_owned),
        fluid_rest: fluid_rest.map(str::to_owned),
    }
}

/// `judge`, the fluids of the world's making resting as `made`.
fn judged(kept: Kept, today: Today, made: &str) -> Origin {
    judge(kept, today, || made.to_owned())
}

/// For a world that has all it needs: nothing is computed that only a world that learns reads.
fn known(kept: Kept, today: Today) -> Origin {
    judge(kept, today, || {
        panic!("a world that knows how its fluid rested is not to learn it")
    })
}

#[test]
fn a_new_world_learns_what_it_is_made_with() {
    let found = judged(Kept::default(), today("c", "b", "r"), "r");
    let learns = vec![
        (MetaKey::CreationContentHash, "b".to_owned()),
        (MetaKey::FluidRestHash, "r".to_owned()),
    ];
    let expected = Origin {
        change: ContentChange::First,
        content_as_made: true,
        fluid_as_made: true,
        learns,
    };
    assert_eq!(found, expected);
}

/// The hash of the last opening is written last: a world without it is new, whatever an opening stopped half way left,
/// maybe with other packs. What it left is written over, never compared with.
#[test]
fn an_opening_stopped_half_way_begins_again() {
    let clean = judged(Kept::default(), today("c", "b", "r"), "r");
    for (blocks, fluid_rest) in [
        (Some("b"), None),
        (Some("b"), Some("r")),
        (Some("other"), Some("other")),
    ] {
        let stopped = Kept {
            content: None,
            ..kept("", blocks, fluid_rest)
        };
        assert_eq!(judged(stopped, today("c", "b", "r"), "r"), clean);
    }
}

#[test]
fn a_world_that_knows_its_making_learns_nothing_and_is_compared_with_it() {
    let world = || kept("c", Some("b"), Some("r"));
    let same = known(world(), today("c", "b", "r"));
    assert_eq!(same.change, ContentChange::Same);
    assert!(same.content_as_made && same.fluid_as_made);
    assert!(same.learns.is_empty());
    // An item changed: neither the blocks nor what a flow reads of them.
    let item = known(world(), today("c2", "b", "r"));
    let previous = "c".to_owned();
    assert_eq!(item.change, ContentChange::Changed { previous });
    assert!(item.content_as_made && item.fluid_as_made);
    // A block the land does not name, then how a fluid spreads.
    let block = known(world(), today("c2", "b2", "r"));
    assert!(!block.content_as_made && block.fluid_as_made);
    let fluid = known(world(), today("c", "b", "r2"));
    assert!(fluid.content_as_made && !fluid.fluid_as_made);
    assert!(item.learns.is_empty() && block.learns.is_empty() && fluid.learns.is_empty());
}

/// It learns how its fluid rested when it was made, not how it does with today's packs.
#[test]
fn a_world_too_old_to_know_learns_only_what_is_still_true() {
    let first_blocks = kept("c", Some("b"), None);
    let found = judged(first_blocks, today("c", "b", "r2"), "r");
    assert!(found.content_as_made && !found.fluid_as_made);
    assert_eq!(found.learns, [(MetaKey::FluidRestHash, "r".to_owned())]);
    // Its blocks are others, or it cannot tell: it never will.
    for blocks in [Some("other"), None] {
        let found = known(kept("c", blocks, None), today("c", "b", "r"));
        assert!(!found.content_as_made && !found.fluid_as_made);
        assert!(found.learns.is_empty());
    }
}
