//! The `strikes` section: what is told to clients, what the server keeps, and every wrong one with its file.

use super::consumed::{problems, with_items};
use super::*;
use crate::items::{StrikeBlow, Strikes};

const BLADE: &str = r#"(
    durability: (max: 200, costs: (strike: 2)),
    strikes: (harm: "mymod:blow", blows: [
        (amount: 4, every_s: 0.5, arc: 60),
        (amount: 6.5, every_s: 0.9, lands_s: 0.25, arc: 120, push: 5, most: 3),
    ]),
)"#;

#[test]
fn a_weapon_is_a_chain_of_blows_whose_effect_the_server_keeps() {
    let loaded = with_items(&[("blade.ron", BLADE), ("stick.ron", "()")]).unwrap();
    let get = |name: &str| loaded.items.get(loaded.items.id_of(name).unwrap()).unwrap();
    assert_eq!(get("mymod:stick").strikes, None);
    let told = Strikes {
        reach: 12_288,
        chain_ms: 600,
        blows: vec![
            StrikeBlow {
                arc: 60,
                every_ms: 500,
                lands_ms: 150,
            },
            StrikeBlow {
                arc: 120,
                every_ms: 900,
                lands_ms: 250,
            },
        ],
    };
    assert_eq!(get("mymod:blade").strikes, Some(told));
    let costs = &get("mymod:blade").durability.as_ref().unwrap().costs;
    assert_eq!(costs.strike, 2);

    let kept: Vec<_> = loaded.rules.striking.iter().collect();
    let [("mymod:blade", rules)] = kept[..] else {
        panic!("{kept:?}");
    };
    assert_eq!(rules.harm, "mymod:blow");
    let does = |blow: &crate::items::BlowRules| (blow.amount, blow.most, blow.push);
    let does: Vec<_> = rules.blows.iter().map(does).collect();
    assert_eq!(does, [(4000, 1, 0), (6500, 3, 5000)]);

    let built = crate::snapshot::build_snapshot(
        &loaded.registry,
        &loaded.items,
        &loaded.bodies,
        &loaded.screens,
        &loaded.skies,
        &crate::gauges::GaugeTable::default(),
        &Default::default(),
        &crate::modes::ModeTable::default(),
    )
    .unwrap();
    let read = crate::snapshot::verify_snapshot(built.hash, built.preimage_len, &built.compressed);
    let read = read.unwrap();
    let blade = read.items().get(read.items().id_of("mymod:blade").unwrap());
    assert_eq!(blade.unwrap().strikes, get("mymod:blade").strikes);
}

#[test]
fn a_wrong_strike_is_told_with_its_file() {
    let one = |blow: &str| format!(r#"(strikes: (harm: "mymod:blow", blows: [({blow})]))"#);
    let with = |more: &str| {
        format!(r#"(strikes: (harm: "mymod:blow", {more}, blows: [(amount: 1, every_s: 1)]))"#)
    };
    let many = "(amount: 1, every_s: 1),".repeat(9);
    let wrong = [
        (one("amount: 0, every_s: 1"), "`amount` is above 0"),
        (one("amount: -2, every_s: 1"), "`amount` is above 0"),
        (one("amount: 1, every_s: 0.05"), "0.1 to 10"),
        (one("amount: 1, every_s: -1"), "0.1 to 10"),
        (
            one("amount: 1, every_s: 0.5, lands_s: 0.6"),
            "0 to its `every_s`",
        ),
        (one("amount: 1, every_s: 1, arc: 361"), "0 to 360"),
        (one("amount: 1, every_s: 1, most: 0"), "`most` is from 1"),
        (one("amount: 1, every_s: 1, push: 21"), "`push` is from 0"),
        (with("reach: 9"), "0.5 to 8"),
        (with("reach: 0"), "0.5 to 8"),
        (with("chain_s: 11"), "`chain_s` is from 0 to 10"),
        (
            r#"(strikes: (harm: "mymod:blow", blows: []))"#.to_owned(),
            "expected 1 to 8",
        ),
        (
            format!(r#"(strikes: (harm: "mymod:blow", blows: [{many}]))"#),
            "9 `blows`",
        ),
        (
            r#"(strikes: (harm: "other:blow", blows: [(amount: 1, every_s: 1)]))"#.to_owned(),
            "other:blow",
        ),
        (
            "(durability: (max: 9, costs: (strike: 3)))".to_owned(),
            "the cost of what `strikes`",
        ),
    ];
    for (file, said) in wrong {
        let told = problems(&[("blade.ron", &file)]);
        assert!(
            told.contains("blade.ron") && told.contains(said),
            "{file}: {told}"
        );
    }
}

/// The game's own weapons are read, and each names a harm there is.
#[test]
fn the_swords_of_the_game_strike() {
    let shipped = crate::test_support::shipped();
    let swords = shipped
        .items
        .iter()
        .filter(|(_, item)| item.name.ends_with("_sword"));
    let chains: Vec<usize> = swords
        .map(|(_, item)| {
            item.strikes
                .as_ref()
                .map_or(0, |strikes| strikes.blows.len())
        })
        .collect();
    assert_eq!(chains, [3; 5]);
}
