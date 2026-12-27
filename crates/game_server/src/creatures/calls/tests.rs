//! Who hears a call or one at work, and from how far.

use super::super::tests::{MORNING, Shipped, feet, field, shipped_and};
use super::*;

/// One that calls at once and for ever, and one that heeds it.
const CALLER: &str = r#"(body: "cow", calls: {"here": (reaches: 20), "alarm": ()},
    does: [(name: "wait", do: stand(s: 1000))], voice: [(call: "here", every_s: 0.5)])"#;
const HEARER: &str = r#"(body: "cow", gauges: {"calm": (max: 1000, start: 0)}, senses: (hears: 1), calls: {"here": ()},
    heeds: [(call: "here", of: one_of(["caller"]), gauge: "calm", adds: 1)],
    does: [(name: "wait", do: stand(s: 1000))])"#;

fn both(hearer: &str) -> Shipped {
    shipped_and(&[("caller.ron", CALLER), ("hearer.ron", hearer)])
}

/// What one of `hearer` came to, `x` blocks from one that called for ten seconds.
fn calm(hearer: &str, x: i32) -> i32 {
    let (shipped, world) = (both(hearer), field());
    let mut creatures = Creatures::default();
    shipped.put(&mut creatures, &world, "caller", 0, 0);
    let id = shipped.put(&mut creatures, &world, "hearer", x, 0);
    for _ in 0..10 * TICK_HZ {
        creatures.tick(&shipped.kinds, shipped.land(&world), MORNING, 100);
    }
    assert!(creatures.called.len() >= 5);
    let rules = &(shipped
        .kinds
        .get(shipped.kinds.named("hearer").unwrap())
        .unwrap())
    .rules;
    creatures
        .get(id)
        .unwrap()
        .mind
        .gauge(rules, 0, creatures.now)
}

#[test]
fn a_call_is_heard_as_far_as_it_reaches_by_who_heeds_it() {
    assert!(calm(HEARER, 18) >= 5_000);
    assert_eq!(calm(HEARER, 22), 0);
    let deaf = HEARER.replace("hears: 1", "hears: 0.5");
    assert!(calm(&deaf, 8) >= 5_000);
    assert_eq!(calm(&deaf, 12), 0);
    let asleep = HEARER.replace("do: stand", "do: sleep");
    assert!(calm(&asleep, 8) >= 5_000);
    assert_eq!(calm(&asleep, 12), 0);
    // Another call, or that of another kind.
    assert_eq!(
        calm(&HEARER.replace(r#"call: "here""#, r#"call: "alarm""#), 5),
        0
    );
    assert_eq!(
        calm(&HEARER.replace(r#"["caller"]"#, r#"["hearer"]"#), 5),
        0
    );
}

/// One that is not heeded is a noise like another: who hunts by ear comes.
#[test]
fn a_call_is_sensed_like_a_step() {
    let hunter = r#"(body: "wolf", senses: (hears: 1),
        does: [(name: "stalk", do: approach(who: one_of(["caller"]), stops: 2))])"#;
    let shipped = shipped_and(&[("caller.ron", CALLER), ("hunter.ron", hunter)]);
    let world = field();
    let mut creatures = Creatures::default();
    shipped.put(&mut creatures, &world, "caller", 0, 0);
    let id = shipped.put(&mut creatures, &world, "hunter", 16, 0);
    for _ in 0..30 * TICK_HZ {
        creatures.tick(&shipped.kinds, shipped.land(&world), MORNING, 100);
    }
    let far = apart(creatures.get(id).unwrap().state.pos, feet(0, 0, 0));
    assert!(far < 5.0, "{far}");
}

/// The same work in the same place is heard less and less; elsewhere, or later, as at first.
#[test]
fn one_gets_used_to_the_same_work() {
    let now = 100;
    let mut noise = Noise {
        last: now,
        from: None,
        times: 0,
        is_new: true,
    };
    let mut works = |x| {
        noise.comes_from(feet(x, 0, 0));
        noise.loud()
    };
    let (first, second) = (works(0), works(3));
    assert!((first - WORK_HEARD).abs() < 0.01 && second < first);
    for _ in 0..99 {
        works(0);
    }
    let last = works(0);
    assert!((last - WORK_HEARD * NEVER_USED_TO).abs() < 0.01, "{last}");
    assert!((works(40) - WORK_HEARD).abs() < 0.01);
}

#[test]
fn work_is_forgotten_after_a_while() {
    let (shipped, world) = (both(HEARER), field());
    let mut creatures = Creatures::default();
    shipped.put(&mut creatures, &world, "hearer", 0, 0);
    creatures.hear_work(PlayerId::new(1).unwrap());
    for _ in 0..=SAME_FOR {
        assert_eq!(creatures.noisy.len(), 1);
        creatures.meet(Vec::new(), &shipped.kinds);
        creatures.tick(&shipped.kinds, shipped.land(&world), MORNING, 100);
    }
    creatures.meet(Vec::new(), &shipped.kinds);
    assert!(creatures.noisy.is_empty());
}
