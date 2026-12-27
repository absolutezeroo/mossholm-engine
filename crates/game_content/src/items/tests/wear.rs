//! The `durability` section: what it says when little is written, and every wrong cost or end.

use super::consumed::{problems, with_items};
use super::*;

const TOOL: &str = r#"tool: (class: "mymod:pick", speed: 200)"#;

#[test]
fn an_item_says_what_its_uses_cost_and_its_end() {
    let saw = format!(
        r#"(durability: (max: 750, costs: (mine: 2, use: 3), at_end: becomes("mymod:shard")), {TOOL})"#
    );
    let loaded = with_items(&[
        ("plain.ron", "(durability: (max: 60))"),
        ("saw.ron", &saw),
        ("shard.ron", "(stack: (max: 1))"),
        (
            "wand.ron",
            "(durability: (max: 9, costs: (use: 1), at_end: broken))",
        ),
    ])
    .unwrap();
    let wears = |name: &str| {
        let item = loaded.items.get(loaded.items.id_of(name).unwrap()).unwrap();
        item.durability.clone().unwrap()
    };
    // What was written before costs and ends were: one use a block, then nothing is left of it.
    let plain = wears("mymod:plain");
    assert_eq!(plain, Durability::of(60));
    assert_eq!((plain.costs.mine, plain.costs.told), (1, 0));
    assert_eq!(plain.at_end(), &AtEnd::Gone);
    let saw = wears("mymod:saw");
    assert_eq!((saw.costs.mine, saw.costs.told), (2, 3));
    assert_eq!(saw.at_end(), &AtEnd::Becomes("mymod:shard".to_owned()));
    let wand = wears("mymod:wand");
    assert_eq!((wand.costs.mine, wand.costs.told), (1, 1));
    assert_eq!(wand.at_end(), &AtEnd::Broken);
}

/// One that can be mended is there to be mended, unless its file says otherwise or it is consumed.
#[test]
fn what_can_be_mended_breaks_and_is_kept() {
    let mends = r#"mends: [(with: "mymod:bar", percent: 25, at: ["mymod:hand"])]"#;
    let end = |rest: &str, more: &str| {
        let file = format!("(durability: (max: 60, {mends}{rest}){more})");
        let loaded = with_items(&[("bar.ron", "()"), ("pick.ron", &file)]).unwrap();
        let pick = loaded.items.id_of("mymod:pick").unwrap();
        let durability = loaded.items.get(pick).unwrap().durability.clone().unwrap();
        assert_eq!(durability.mends.len(), 1);
        durability.at_end().clone()
    };
    assert_eq!(end("", ""), AtEnd::Broken);
    assert_eq!(end(", at_end: gone", ""), AtEnd::Gone);
    assert_eq!(end("", ", consumed: (takes_s: 1)"), AtEnd::Gone);

    // Nor is one destroyed with the stacks inside it.
    let bag = "(durability: (max: 60), holds: (slots: 4, per_slot: 9))";
    let loaded = with_items(&[("bag.ron", bag)]).unwrap();
    let bag = loaded.items.get(loaded.items.id_of("mymod:bag").unwrap());
    let durability = bag.unwrap().durability.clone().unwrap();
    assert_eq!(durability.at_end(), &AtEnd::Broken);
}

#[test]
fn an_item_is_worn_out_once_its_uses_are_taken() {
    let loaded = with_items(&[("pick.ron", "(durability: (max: 60))"), ("bar.ron", "()")]).unwrap();
    let get = |name: &str| loaded.items.get(loaded.items.id_of(name).unwrap()).unwrap();
    let pick = get("mymod:pick");
    assert!(!pick.is_worn_out(59) && pick.is_worn_out(60) && pick.is_worn_out(u16::MAX));
    assert!(!get("mymod:bar").is_worn_out(u16::MAX));
}

#[test]
fn a_wrong_cost_or_end_is_told_with_its_file() {
    let others = [
        ("pile.ron", "()"),
        ("bag.ron", "(holds: (slots: 4, per_slot: 9))"),
    ];
    for (file, expected) in [
        (format!("(durability: (max: 5, costs: (mine: 1001)), {TOOL})"), "`mine` costs 1001"),
        ("(durability: (max: 5, costs: (use: 1001)))".to_owned(), "`use` costs 1001"),
        ("(durability: (max: 5, costs: (mine: 2)))".to_owned(), "the cost of a `tool`"),
        ("(durability: (max: 5, costs: (dig: 2)))".to_owned(), "dig"),
        (
            r#"(durability: (max: 5, mends: [(with: "mymod:pile", percent: 0, at: [])]))"#.to_owned(),
            "mends 0 percent",
        ),
        (
            r#"(durability: (max: 5, mends: [(with: "mymod:pile", percent: 101, at: [])]))"#
                .to_owned(),
            "mends 101 percent",
        ),
        (r#"(durability: (max: 5, at_end: becomes("mymod:thing")))"#.to_owned(), "becomes itself"),
        (r#"(durability: (max: 5, at_end: becomes("mymod:none")))"#.to_owned(), "is no item"),
        (r#"(durability: (max: 5, at_end: becomes("mymod:pile")))"#.to_owned(), "stacks to 99"),
        (
            r#"(durability: (max: 5, at_end: becomes("mymod:bag")), holds: (slots: 5, per_slot: 9))"#
                .to_owned(),
            "`holds` less",
        ),
        (
            "(durability: (max: 5, at_end: broken), consumed: (takes_s: 1))".to_owned(),
            "see its `leaves`",
        ),
        (
            "(durability: (max: 5, at_end: gone), holds: (slots: 4, per_slot: 9))".to_owned(),
            "`holds` stacks",
        ),
    ] {
        let told = problems(&[others[0], others[1], ("thing.ron", &file)]);
        assert!(told.contains(expected), "{file}: {told}");
        assert!(told.contains("thing.ron"), "{told}");
    }
}
