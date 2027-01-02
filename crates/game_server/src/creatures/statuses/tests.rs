//! What a status does to a creature, how long, and what follows it.

use game_content::blocks::ServerRules;
use game_content::pack_rules::{HarmSource, StatusSource, load_harms, load_statuses};
use game_content::test_support::{GAME_DIR, GAME_HARM_FILES, GAME_PACK_ID, GAME_STATUS_FILES};
use game_sim::GaugeNames;

use super::super::tests::{MORNING, Shipped, field, gauge, shipped_and};
use super::*;
use crate::creatures::TickShare;
use crate::mechanisms::{FlowRules, TouchRules};

const LIFE: &str = "mossholm_survival:life";
pub(in crate::creatures) const SECOND: u32 = TICK_HZ;

/// Statuses of the test's own, one for each thing tried.
const STATUSES: [(&str, &str); 7] = [
    (
        "big.ron",
        r#"(gauges: [(gauge: "mossholm_survival:life", max: 5)])"#,
    ),
    (
        "slow.ron",
        r#"(lasts_s: 1, body: (walk: -30), then: "mossholm_survival:tired")"#,
    ),
    ("tired.ron", "(lasts_s: 1, body: (walk: -10))"),
    (
        "quick.ron",
        "(lasts_s: 10, again: stack(3), body: (walk: 20))",
    ),
    (
        "rot.ron",
        r#"(lasts_s: 10, gauges: [(gauge: "mossholm_survival:life", once: -1, each_s: -1)])"#,
    ),
    ("brief.ron", "(lasts_s: 2, body: (walk: 20))"),
    ("ward.ron", r#"(resists: {"mossholm_survival:burn": 100})"#),
];

/// One creature of a kind that lives by its life alone, with the statuses above.
pub(in crate::creatures) fn there() -> (Shipped, BodyRules, Creatures, CreatureId) {
    let there = shipped_and(&[(
        "one.ron",
        r#"(body: "cow", gauges: {"life": (max: 10, at_min: die)},
            does: [(name: "idle", do: stand(s: 1000))])"#,
    )]);
    let bodies = bodies();
    let mut creatures = Creatures::default();
    let id = there.put(&mut creatures, &field(), "one", 0, 0);
    (there, bodies, creatures, id)
}

/// What the game's blocks, fluids and harms do to a body, with the statuses above beside its own.
pub(in crate::creatures) fn bodies() -> BodyRules {
    bodies_with(|_| {})
}

/// The same, once `change` has changed what the blocks and the fluids do.
pub(in crate::creatures) fn bodies_with(change: impl FnOnce(&mut ServerRules)) -> BodyRules {
    let mut loaded = game_content::test_support::shipped();
    change(&mut loaded.rules);
    let manifest = loaded.manifest(GAME_PACK_ID).unwrap();
    let harms = HarmSource {
        dir: GAME_DIR,
        manifest,
        files: &GAME_HARM_FILES,
    };
    let harms = load_harms(&[harms], &loaded).unwrap();
    // Beside the pack's own, which its blocks and its gauges name.
    let mut files: Vec<_> = (GAME_STATUS_FILES.iter().copied())
        .chain(STATUSES)
        .collect();
    files.sort_unstable();
    let statuses = StatusSource {
        dir: GAME_DIR,
        manifest,
        files: &files,
        changes: &[],
    };
    let statuses = load_statuses(&[statuses], &loaded, &harms).unwrap();
    let names = GaugeNames(loaded.gauges.table());
    let touch = TouchRules::new(&loaded.rules.touch, &harms, &loaded.registry);
    let (rules, blocks) = (&loaded.rules, &loaded.registry);
    let flow = FlowRules::new(&rules.fluids, &rules.floodable, blocks);
    BodyRules::new(flow.into(), touch.into(), &names).with_statuses(&statuses, &names)
}

pub(in crate::creatures) fn ticks(
    creatures: &mut Creatures,
    (there, bodies): (&Shipped, &BodyRules),
    count: u32,
) {
    let world = field();
    for _ in 0..count {
        creatures.tick(
            &there.kinds,
            there.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
        creatures.end_due_statuses(bodies, &there.kinds);
    }
}

fn walk(creatures: &Creatures, id: CreatureId) -> i16 {
    creatures.all[&id].lasts.body.walk
}

#[test]
fn a_status_changes_the_body_for_its_time_and_the_next_follows() {
    let (there, bodies, mut creatures, id) = there();
    let with = (&bodies, &there.kinds);
    let slow = "mossholm_survival:slow";
    creatures.give_status(id, (slow, None), with).unwrap();
    assert_eq!(walk(&creatures, id), -30);
    assert_eq!(creatures.status_of(id, slow), Some(Some(1.0)));
    ticks(&mut creatures, (&there, &bodies), SECOND + 1);
    assert_eq!(creatures.status_of(id, slow), None);
    assert_eq!(walk(&creatures, id), -10, "what follows it");
    ticks(&mut creatures, (&there, &bodies), SECOND + 1);
    assert_eq!(walk(&creatures, id), 0);
    assert!(creatures.ends.is_empty());
}

#[test]
fn a_status_stacks_as_its_file_says_and_is_taken_off() {
    let (there, bodies, mut creatures, id) = there();
    let with = (&bodies, &there.kinds);
    let quick = "mossholm_survival:quick";
    for walked in [20, 40, 60, 60] {
        creatures.give_status(id, (quick, None), with).unwrap();
        assert_eq!(walk(&creatures, id), walked);
    }
    assert_eq!(creatures.ends.len(), 1, "one end noted for each creature");
    creatures.take_status(id, quick, with).unwrap();
    assert_eq!(walk(&creatures, id), 0);
    assert!(creatures.ends.is_empty());
    assert!(creatures.take_status(id, quick, with).is_err());
    let none = creatures.give_status(id, ("mossholm_survival:none", None), with);
    assert!(none.is_err());
    creatures.take_away(id).unwrap();
    assert!(creatures.give_status(id, (quick, None), with).is_err());
}

#[test]
fn a_status_moves_a_gauge_at_once_and_as_time_passes() {
    let (there, bodies, mut creatures, id) = there();
    let life = |creatures: &Creatures| creatures.gauge_of(id, LIFE, &there.kinds).unwrap();
    assert_eq!(life(&creatures), 10_000);
    let rot = ("mossholm_survival:rot", None);
    creatures
        .give_status(id, rot, (&bodies, &there.kinds))
        .unwrap();
    assert_eq!(life(&creatures), 9_000);
    ticks(&mut creatures, (&there, &bodies), 2 * SECOND);
    let after = life(&creatures);
    assert!((6_900..=7_100).contains(&after), "{after}");
}

/// For as long as its file says that it has it, given again in place of once more; then it goes as its time is over.
#[test]
fn one_has_a_status_while_something_is_so() {
    has_it_while_it_is_so("quick", "");
}

/// One that lasts little does not end between two looks of one that looks about seldom.
#[test]
fn a_brief_status_lasts_on_one_that_looks_seldom() {
    has_it_while_it_is_so("brief", "senses: (sees: (range: 8), every_s: 5),");
}

fn has_it_while_it_is_so(status: &str, senses: &str) {
    let file = format!(
        r#"(body: "cow", {senses} gauges: {{"life": (max: 10, at_min: die)}},
            statuses: [(status: "{status}", when: gauge(name: "life", under: 5))],
            does: [(name: "idle", do: stand(s: 1000))])"#
    );
    let there = shipped_and(&[("one.ron", &file[..])]);
    let bodies = bodies();
    let mut creatures = Creatures::default();
    let id = there.put(&mut creatures, &field(), "one", 0, 0);
    ticks(&mut creatures, (&there, &bodies), 2 * SECOND);
    assert_eq!(walk(&creatures, id), 0);
    (creatures.add_to_gauge(id, (LIFE, -6000), &there.kinds)).unwrap();
    for _ in 0..15 {
        ticks(&mut creatures, (&there, &bodies), 2 * SECOND);
        assert_eq!(walk(&creatures, id), 20, "once, not more and more");
    }
    (creatures.add_to_gauge(id, (LIFE, 6000), &there.kinds)).unwrap();
    ticks(&mut creatures, (&there, &bodies), 12 * SECOND);
    assert_eq!(walk(&creatures, id), 0);
}

#[test]
fn a_status_keeps_a_harm_off() {
    let (there, bodies, mut creatures, id) = there();
    let burn = bodies.touch.kind("mossholm_survival:burn").unwrap();
    let burn = bodies.kind(burn).unwrap();
    let ward = ("mossholm_survival:ward", None);
    creatures
        .give_status(id, ward, (&bodies, &there.kinds))
        .unwrap();
    assert_eq!(creatures.status_of(id, ward.0), Some(None));
    let harmed = creatures.harm_asked(id, (burn, 4000), None, &there.kinds);
    assert!(harmed.is_err(), "it takes nothing from it");
}

/// What goes on giving one has it last its whole time and no more, whatever its file says of one that is given again; and
/// what it does once is done once.
#[test]
fn one_that_is_given_without_end_lasts_as_ever() {
    for (status, does_once) in [
        ("mossholm_survival:poison", false),
        ("mossholm_survival:quick", false),
        ("mossholm_survival:rot", true),
    ] {
        let (shipped, bodies, mut creatures, id) = there();
        let known = (&bodies, &shipped.kinds);
        creatures.renew_status(id, status, known);
        let whole = creatures.status_of(id, status).unwrap().unwrap();
        let first = gauge((&creatures, &shipped.kinds), id, LIFE).unwrap();
        assert_eq!(first < 10_000, does_once, "{status}");
        for _ in 0..3 * SECOND {
            creatures.now += 1;
            creatures.renew_status(id, status, known);
            let left = creatures.status_of(id, status).unwrap().unwrap();
            assert!(left <= whole && left >= whole - 1.1, "{status}: {left}");
        }
        let held = &creatures.all[&id].lasts.held;
        assert_eq!((held.len(), held[0].times), (1, 1), "{status}");
        assert_eq!(creatures.ends.len(), 1, "{status}");
    }
}
