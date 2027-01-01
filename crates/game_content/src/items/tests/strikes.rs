//! The `strikes` section: what is told to clients, what the server keeps, and every wrong one with its file.

use super::MOD_MANIFEST;
use super::consumed::{problems, with_items};
use crate::blocks::{PackSource, load_packs};
use crate::items::{Holding, StrikeBlow, Strikes};
use crate::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};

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

/// Its harm, its times and its blows are held to what an item's are, and only a game's pack has one.
#[test]
fn a_bare_hand_is_the_games_and_wrong_ones_are_told() {
    let packs = |hand: &'static str, game: bool| {
        let engine = PackSource {
            dir: ENGINE_DIR,
            manifest: ENGINE_MANIFEST,
            block_files: &ENGINE_BLOCK_FILES,
            tag_files: &[],
            item_files: &[],
            item_change_files: &[],
            projectile_files: &[],
            body_files: &[],
            body_change_files: &[],
            screen_files: &[],
            sky_files: &[],
            gauge_files: &[],
            gauge_change_files: &[],
            mode_files: &[],
            mode_change_files: &[],
            hand_files: &[],
        };
        let manifest = if game {
            MOD_MANIFEST.replacen('(', "(game: true, ", 1)
        } else {
            MOD_MANIFEST.to_owned()
        };
        let pack = PackSource {
            dir: "content/mymod",
            manifest: &manifest,
            block_files: &[],
            hand_files: &[("player/hand.ron", hand)],
            ..engine
        };
        load_packs(&[engine, pack]).map_err(|error| error.to_string())
    };
    const HAND: &str = r#"(harm: "mymod:blow", reach: 2, blows: [(amount: 1, every_s: 0.4)])"#;
    let loaded = packs(HAND, true).unwrap();
    let hand = loaded.items.hand().unwrap();
    assert_eq!((hand.reach, hand.blows[0].every_ms), (8192, 400));
    assert_eq!(loaded.rules.striking.hand().unwrap().harm, "mymod:blow");
    for (hand, game, said) in [
        (HAND, false, "only a game pack"),
        (
            r#"(harm: "mymod:blow", blows: [])"#,
            true,
            "expected 1 to 8",
        ),
        (
            r#"(harm: "other:blow", blows: [(amount: 1, every_s: 1)])"#,
            true,
            "other:blow",
        ),
        ("(blows: [])", true, "harm"),
    ] {
        let told = packs(hand, game).unwrap_err();
        assert!(
            told.contains("mymod/player/hand.ron") && told.contains(said),
            "{told}"
        );
    }
}

/// What strikes with a thing in hand: its own blows, or the bare hand's.
#[test]
fn what_does_not_strike_by_itself_strikes_as_a_hand() {
    let shipped = crate::test_support::shipped();
    let items = &shipped.items;
    let get = |name: &str| items.get(items.id_of(name).unwrap()).unwrap();
    let sword = get("mossholm_survival:iron_sword");
    let own = |item, worn_out, count| {
        let held = Holding {
            item,
            worn_out,
            count,
        };
        items.strikes(Some(held)).unwrap().1
    };
    assert!(own(sword, false, Some(1)) && own(sword, false, None));
    assert!(!own(sword, true, Some(1)) && !own(sword, false, Some(2)));
    assert!(!own(get("mossholm_survival:stick"), false, Some(1)));
    assert_eq!(items.strikes(None), Some((items.hand().unwrap(), false)));
    let none = items.clone().with_hand(None).unwrap();
    assert_eq!(none.strikes(None), None);
}
