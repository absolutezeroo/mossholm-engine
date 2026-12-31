//! The game's creatures, lived in, and what a lab refuses.

use super::super::tests::{Shipped, shipped, shipped_and};
use super::*;

fn lived(content: &Shipped, kinds: &[(&str, u32)], days: f32) -> CreatureLabReport {
    let lab = CreatureLab {
        kinds: (kinds.iter())
            .map(|&(name, count)| (name.to_owned(), count))
            .collect(),
        floor: None,
        days,
    };
    of(content, &lab).unwrap()
}

fn of(content: &Shipped, lab: &CreatureLab) -> Result<CreatureLabReport, CreatureLabError> {
    let day = first_day();
    let land = (&content.blocks, &content.bodies, &content.harms);
    live(&content.kinds, land, (day.anchor(), Daylight::DEFAULT), lab)
}

/// The game's day, from the first tick of a world on.
pub(super) fn first_day() -> WorldDay {
    let packs = game_content::test_support::shipped();
    WorldDay::first(packs.skies.world().map(|(_, rules)| rules), 0)
}

/// A day of each, alone with its own: none is without anything to do, and one that eats does not starve.
#[test]
fn the_shipped_creatures_live_through_a_day() {
    let content = shipped();
    for (name, _) in content.creatures.iter() {
        let report = lived(&content, &[(name, 2)], 1.0);
        let text = report.to_text();
        let [kind] = &report.kinds[..] else {
            panic!("{text}");
        };
        assert!(kind.idle < 0.2, "{text}");
        assert!(kind.travelled > 20.0, "{text}");
        let whole: f32 = kind.deeds.iter().map(|deed| deed.share).sum();
        assert!((whole + kind.idle - 1.0).abs() < 1e-3, "{text}");
        for gauge in kind.gauges.iter().filter(|gauge| gauge.added_to) {
            assert!(gauge.mean > 20.0 && gauge.highest > 50.0, "{text}");
        }
    }
}

/// Wolves among does for two days: they hunt when they are hungry, eat what they kill, and do not kill for nothing.
#[test]
fn the_shipped_hunters_live_on_their_prey() {
    let content = shipped();
    let report = lived(&content, &[("wolf", 3), ("doe", 12)], 2.0);
    let text = report.to_text();
    let [wolves, does] = &report.kinds[..] else {
        panic!("{text}");
    };
    assert_eq!(wolves.killed, 0, "{text}");
    assert!((1..12).contains(&does.killed), "{text}");
    let chase = wolves.deeds.iter().find(|deed| deed.name == "chase");
    assert!(chase.unwrap().a_day > 0.0, "{text}");
    assert!(text.contains("killed by the others"), "{text}");
}

/// What is counted is what was done: so long at each, begun so many times.
#[test]
fn a_lab_counts_what_is_done() {
    let files = [(
        "statue.ron",
        r#"(body: "cow", senses: (sees: (range: 4, angle: 90), hears: 1, smells: 0), does: [
            (name: "stand", do: stand(s: (2, 2))),
            (name: "never", when: knows(who: player), do: stand(s: (1, 1))),
        ])"#,
    )];
    let content = shipped_and(&files);
    let report = lived(&content, &[("statue", 3)], 0.1);
    let text = report.to_text();
    // It does something on no block: any whole one will do, and the first of all is a thin branch.
    let floor = content.blocks.id_of(&report.floor).unwrap();
    assert!(is_whole(&content.blocks, floor), "{text}");
    let kind = &report.kinds[0];
    assert_eq!((kind.count, kind.travelled), (3, 0.0));
    let [stand, never] = &kind.deeds[..] else {
        panic!("{text}");
    };
    assert!(stand.share > 0.95, "{text}");
    assert!((stand.lasted - 2.0).abs() < 0.2, "{text}");
    assert_eq!((never.share, never.a_day), (0.0, 0.0));
    assert!(text.contains("never did: never"), "{text}");
}

#[test]
fn what_cannot_be_lived_in_is_refused() {
    let content = shipped();
    let good = CreatureLab {
        kinds: vec![("cow".to_owned(), 1)],
        floor: Some("mossholm_survival:stone".to_owned()),
        days: 0.01,
    };
    let report = of(&content, &good).unwrap();
    assert_eq!(report.floor, "mossholm_survival:stone");
    let with = |change: fn(&mut CreatureLab)| {
        let mut lab = good.clone();
        change(&mut lab);
        of(&content, &lab).unwrap_err()
    };
    let kind = with(|lab| lab.kinds[0].0 = "nobody".to_owned());
    assert_eq!(kind, CreatureLabError::NoKind("nobody".to_owned()));
    let block = with(|lab| lab.floor = Some("nothing".to_owned()));
    assert_eq!(block, CreatureLabError::NoBlock("nothing".to_owned()));
    assert_eq!(
        with(|lab| lab.kinds.clear()),
        CreatureLabError::Many(0, MOST)
    );
    let many = with(|lab| lab.kinds[0].1 = MOST + 1);
    assert_eq!(many, CreatureLabError::Many(MOST + 1, MOST));
    for days in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let lab = CreatureLab {
            days,
            ..good.clone()
        };
        assert!(matches!(of(&content, &lab), Err(CreatureLabError::Days(_))));
    }
}
